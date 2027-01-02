use super::*;
use crate::bucket::{AWAY, Bucket};
use crate::s3::{Act, Fake, SECRET, bucket};
use drip_server_core::{Core, Folder, Store};
use std::{
    io,
    net::TcpListener,
    path::PathBuf,
    sync::{Arc, Mutex, atomic::Ordering},
};

const NOW: u64 = 1_800_000_000;

/// A folder that counts the reads and listings of its files.
struct Counting {
    inner: Folder,
    ops: Arc<std::sync::atomic::AtomicUsize>,
}

impl Store for Counting {
    fn read(&self, path: &str, limit: usize) -> io::Result<Option<Vec<u8>>> {
        self.ops.fetch_add(1, Ordering::Relaxed);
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
        self.ops.fetch_add(1, Ordering::Relaxed);
        self.inner.list(folder)
    }
    fn meta(&self, path: &str) -> io::Result<Option<drip_server_core::Meta>> {
        self.inner.meta(path)
    }
    fn touch(&self, path: &str, bytes: &[u8]) -> io::Result<()> {
        self.inner.touch(path, bytes)
    }
    fn is_public(&self, path: &str) -> io::Result<bool> {
        self.inner.is_public(path)
    }
}

struct Temp(PathBuf);
impl Temp {
    fn new(name: &str) -> Self {
        let home = std::env::temp_dir().join(format!("sample-{name}-{}", random().unwrap()));
        std::fs::create_dir(&home).unwrap();
        Self(home)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// One reply of the dashboard over a real connection.
struct DashGot {
    status: u16,
    head: String,
    body: String,
}

impl DashGot {
    fn header(&self, name: &str) -> Option<&str> {
        self.head
            .lines()
            .find_map(|it| it.strip_prefix(&format!("{name}: ")))
    }
    fn cookie(&self) -> String {
        let set = self.header("Set-Cookie").unwrap();
        format!("Cookie: {}\r\n", set.split(';').next().unwrap())
    }
    fn maybe_field(&self, name: &str) -> Option<String> {
        let start = format!("name=\"{name}\" value=\"");
        let at = self.body.find(&start)? + start.len();
        let value = self.body[at..].split('"').next().unwrap();
        Some(
            value
                .replace("&#39;", "'")
                .replace("&quot;", "\"")
                .replace("&lt;", "<")
                .replace("&gt;", ">")
                .replace("&amp;", "&"),
        )
    }
    fn field(&self, name: &str) -> String {
        self.maybe_field(name).expect(name)
    }
    #[track_caller]
    fn has(&self, text: &str) {
        assert!(self.body.contains(text), "{text} isn't in {}", self.body);
    }
    #[track_caller]
    fn lacks(&self, text: &str) {
        assert!(!self.body.contains(text), "{text} is in {}", self.body);
    }
}

const DASH_OWN: &str = "Origin: https://releases.example.com\r\nSec-Fetch-Site: same-origin\r\n";

fn dash_form(fields: &[(&str, &str)]) -> String {
    let safe = |text: &str| -> String {
        text.bytes()
            .map(|it| match it {
                b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' => char::from(it).to_string(),
                b' ' => "+".into(),
                other => format!("%{other:02X}"),
            })
            .collect()
    };
    fields
        .iter()
        .map(|it| format!("{}={}", it.0, safe(it.1)))
        .collect::<Vec<_>>()
        .join("&")
}

fn dash_web(address: std::net::SocketAddr, what: &str, headers: &str, body: &str) -> DashGot {
    use std::io::{Read, Write};
    let mut stream = std::net::TcpStream::connect(address).unwrap();
    stream
        .set_read_timeout(Some(std::time::Duration::from_secs(20)))
        .unwrap();
    let head = format!(
        "{what} HTTP/1.1\r\nHost: x\r\nContent-Length: {}\r\n{}\r\n",
        body.len(),
        headers
    );
    stream.write_all((head + body).as_bytes()).unwrap();
    let mut all = String::new();
    stream.read_to_string(&mut all).unwrap();
    let (head, body) = all.split_once("\r\n\r\n").unwrap();
    DashGot {
        status: head[9..12].parse().unwrap(),
        head: head.into(),
        body: body.into(),
    }
}

fn is_login_page(got: &DashGot) -> bool {
    got.status == 403 && got.body.contains("<h1>Log in</h1>")
}

/// The settings of a server with a new bucket.
fn settings(fake: &Fake, temp: &Temp, name: &str) -> Settings {
    let home = temp.0.join(name);
    let lines = bucket(fake, &home, name);
    std::fs::write(
        home.join("settings"),
        lines + "listen 127.0.0.1:0\ncall 5s\n",
    )
    .unwrap();
    Settings::read(&home).unwrap()
}

fn store(settings: &Settings) -> Bucket {
    Bucket::new(settings.bucket.as_ref().unwrap(), settings).unwrap()
}

#[test]
fn a_bucket_does_what_a_folder_does() {
    let (temp, fake) = (Temp::new("like-a-folder"), Fake::new());
    let folder = Folder::new(&temp.0.join("folder")).unwrap();
    let bucket = store(&settings(&fake, &temp, "like"));
    let both: [&dyn Store; 2] = [&folder, &bucket];
    let [a, b] = both.map(|store| {
        let mut said = vec![];
        let long: Vec<u8> = (0..700_000u32).flat_map(u32::to_le_bytes).collect();
        said.push(format!("{:?}", store.list("a")));
        said.push(format!("{:?}", store.read("a/b/c", 4 << 20)));
        said.push(format!("{:?}", store.create("a/b/c", b"one")));
        said.push(format!("{:?}", store.create("a/b/c", b"two")));
        said.push(format!("{:?}", store.read("a/b/c", 4 << 20)));
        store.replace("a/b/c", &long).unwrap();
        store.replace("a/none", b"").unwrap();
        assert!(store.read("a/b/c", 4 << 20).unwrap().unwrap() == long);
        for at in 0..12 {
            store
                .replace(&format!("a/x{at}"), &[at, b'\n', 0, 255])
                .unwrap();
        }
        assert_eq!(
            store.read("a/b/c", 4).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        assert_eq!(
            store
                .read_all(&["a/b/c".into(), "a/x1".into()], 4)
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidData
        );
        store.replace("ab/c", b"elsewhere").unwrap();
        let names = ["a/x3", "a/x99", "a/none", "a/b", "a/x0"].map(String::from);
        said.push(format!("{:?}", store.list("a")));
        said.push(format!("{:?}", store.list("a/b")));
        said.push(format!("{:?}", store.read_all(&names[..3], 4 << 20)));
        said.push(format!("{:?}", store.read_all(&[], 4 << 20)));
        store.remove("a/b/c").unwrap();
        store.remove("a/b/c").unwrap();
        said.push(format!("{:?}", store.read("a/b/c", 4 << 20)));
        for bad in ["../a", "", "a//b", "a?b", "a%2fb", "a\nurl = \"b\""] {
            assert!(store.read(bad, 4 << 20).is_err() && store.create(bad, b"").is_err());
            assert!(
                store.read_all(&["a".into(), bad.into()], 100).is_err(),
                "{bad}"
            );
        }
        said
    });
    assert_eq!(a, b);
}

/// The promise is tried at each start.
#[test]
fn a_bucket_without_the_promise_is_refused() {
    let (temp, fake) = (Temp::new("careless-bucket"), Fake::new());
    let settings = settings(&fake, &temp, "careless");
    fake.careless.store(true, Ordering::SeqCst);
    assert!(Core::open(settings.storage().unwrap()).is_err());
}

/// What each call does when a request is lost, when only its answer is lost, and when the bucket says that it can't.
#[test]
fn a_second_try_only_where_it_does_no_harm() {
    let (temp, fake) = (Temp::new("retries"), Fake::new());
    let settings = settings(&fake, &temp, "retries");
    let store = store(&settings);
    let mut count = 0;
    // Which acts come first, and whether the call works out then, and what is there in the end.
    let mut one = |acts: &[Act], call: &dyn Fn(&str) -> io::Result<bool>| {
        count += 1;
        let path = format!("try/{count}");
        let begin = fake.count.load(Ordering::SeqCst);
        let acts = acts.to_vec();
        *fake.plan.lock().unwrap() =
            Box::new(move |at, _| acts.get(at - begin).copied().unwrap_or(Act::Good));
        let said = call(&path);
        let asked = fake.count.load(Ordering::SeqCst) - begin;
        *fake.plan.lock().unwrap() = Box::new(|_, _| Act::Good);
        (
            said.map_err(|it| it.kind()),
            asked,
            store.read(&path, 4 << 20).unwrap().is_some(),
        )
    };
    let create = |path: &str| store.create(path, b"new");
    let replace = |path: &str| store.replace(path, b"new").map(|()| true);
    let read = |path: &str| store.read(path, 4 << 20).map(|it| it.is_some());
    let (away, slow) = (Err(AWAY), Act::Says(503, "SlowDown"));
    // Nobody can know whether these are done, so they aren't asked for twice.
    assert_eq!(one(&[Act::Lost], &create), (away, 1, false));
    assert_eq!(one(&[Act::Unheard], &create), (away, 1, true));
    let broken = Act::Says(500, "InternalError");
    assert_eq!(one(&[broken], &create), (away, 1, false));
    assert_eq!(one(&[Act::Says(503, "x")], &create), (away, 1, false));
    // With these the bucket says that it did nothing.
    for act in [
        slow,
        Act::Says(409, "ConditionalRequestConflict"),
        Act::Says(429, "x"),
    ] {
        assert_eq!(one(&[act], &create), (Ok(true), 2, true));
        assert_eq!(one(&[act, act], &create), (away, 2, false));
    }
    for act in [Act::Lost, Act::Unheard, slow, broken] {
        assert_eq!(one(&[act], &replace), (Ok(true), 2, true));
        assert_eq!(one(&[act], &read), (Ok(false), 2, false));
        assert_eq!(one(&[act, act, act], &read), (away, 2, false));
    }
    let denied = Act::Says(403, "AccessDenied");
    assert_eq!(
        one(&[denied], &replace),
        (Err(io::ErrorKind::PermissionDenied), 1, false)
    );
    // One of many that is lost is asked for alone.
    store.replace("many/a", b"a").unwrap();
    let many = |_: &str| {
        let paths = ["many/a", "many/b", "many/a", "many/a"].map(String::from);
        let all = store.read_all(&paths, 4 << 20)?;
        Ok(all
            .iter()
            .map(Option::is_some)
            .eq([true, false, true, true]))
    };
    for act in [Act::Lost, slow] {
        assert_eq!(one(&[Act::Good, act], &many), (Ok(true), 5, false));
    }
    // A name that leads to no bucket isn't an empty store.
    let wrong = format!("{}-other", settings.bucket.as_ref().unwrap());
    let other = Bucket::new(&wrong, &settings).unwrap();
    let why = other.read("a", 4 << 20).unwrap_err().to_string();
    assert!(why.ends_with("404 NoSuchBucket"), "{why}");
    // Nobody listens there any more, so surely nothing was sent.
    let gone = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let gone = Bucket::new(&format!("http://{gone}/a"), &settings).unwrap();
    let why = gone.create("a", b"").unwrap_err();
    assert_eq!(why.kind(), AWAY);
    assert!(
        why.to_string().contains("doesn't answer: curl: (7)"),
        "{why}"
    );
}

/// Neither in an argument that others can see, nor in what the program says.
#[test]
fn nobody_sees_the_secret() {
    let (temp, fake) = (Temp::new("secret"), Fake::new());
    let settings = settings(&fake, &temp, "secret");
    let store = store(&settings);
    let seen = Arc::new(Mutex::new(String::new()));
    let sees = seen.clone();
    *fake.plan.lock().unwrap() = Box::new(move |_, _| {
        let all = std::process::Command::new("ps")
            .args(["-axww", "-o", "args"])
            .output();
        *sees.lock().unwrap() += &String::from_utf8_lossy(&all.unwrap().stdout);
        Act::Says(403, "SignatureDoesNotMatch")
    });
    let mut said = vec![
        store.read("a", 4 << 20).unwrap_err().to_string(),
        store.create("a", b"").unwrap_err().to_string(),
        store
            .read_all(&["a".into(), "b".into()], 100)
            .unwrap_err()
            .to_string(),
        store.list("a").unwrap_err().to_string(),
        Core::open(settings.storage().unwrap())
            .err()
            .unwrap()
            .to_string(),
        format!("{settings:?}"),
    ];
    let key = settings.home.join("bucket.key");
    for text in [
        SECRET.to_string(),
        format!("a b:{SECRET}"),
        format!("a:{SECRET}\"\nurl = \"x\""),
    ] {
        std::fs::write(&key, text).unwrap();
        said.push(settings.storage().err().unwrap());
    }
    std::fs::write(&key, format!("a:{SECRET}")).unwrap();
    assert!(settings.storage().is_ok());
    let mode = std::os::unix::fs::PermissionsExt::from_mode(0o640);
    std::fs::set_permissions(&key, mode).unwrap();
    said.push(settings.storage().err().unwrap());
    assert!(
        said.last()
            .unwrap()
            .contains("others on this computer can read it\n  Fix: ")
    );
    let seen = seen.lock().unwrap();
    assert!(seen.contains("curl -q --config -"));
    for it in said.iter().chain([&*seen]) {
        assert!(!it.contains(SECRET));
    }
}

#[test]
fn one_change_wins_between_two_writers() {
    let temp = Temp::new("writers");
    let fake = Fake::new();
    for settings in [
        Settings::new(&temp.0.join("folder")),
        settings(&fake, &temp, "writers"),
    ] {
        let setups = [
            Setup::new(settings.clone()).unwrap(),
            Setup::new(settings.clone()).unwrap(),
        ];
        let logs = setups.each_ref().map(|setup| {
            setup
                .own("limits")
                .unwrap()
                .values("in.example", "main")
                .unwrap()
        });
        assert_eq!(logs[0].latest().unwrap(), None);
        let barrier = std::sync::Barrier::new(2);
        let results = std::thread::scope(|scope| {
            let both = logs.each_ref().map(|log| {
                scope.spawn(|| {
                    barrier.wait();
                    log.change(0, "Ann", "trial", "one\ntwo")
                })
            });
            both.map(|it| it.join().unwrap())
        });
        assert_eq!(results.iter().filter(|it| it.is_ok()).count(), 1);
        let failed = results.iter().find(|it| it.is_err()).unwrap();
        assert_eq!(
            failed.as_ref().unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        let first = logs[1].latest().unwrap().unwrap();
        assert_eq!(first.text, "one\ntwo");
        assert_eq!(first.who, "Ann");
        assert_eq!(first.reason, "trial");
        assert!(first.when > 0);
        let second = logs[0].change(first.seen, "Ben", "test", "second").unwrap();
        assert_eq!(logs[1].latest().unwrap().unwrap(), second);
    }
}

#[test]
fn a_stale_change_is_refused() {
    let temp = Temp::new("stale");
    let fake = Fake::new();
    for settings in [
        Settings::new(&temp.0.join("folder")),
        settings(&fake, &temp, "stale"),
    ] {
        let setup = Setup::new(settings).unwrap();
        let own = setup.own("limits").unwrap();
        assert!(setup.own("../apps").is_err());
        assert!(own.create("../logins", b"x").is_err());
        assert!(own.values("bad app", "main").is_err());
        assert!(own.values("in.example", "bad channel").is_err());
        let log = own.values("in.example", "main").unwrap();
        let first = log.change(0, "Ann", "trial", "one").unwrap();
        assert_eq!(
            log.change(0, "Ann", "stale", "x").unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(
            log.change(first.seen, "", "stale", "x").unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(log.latest().unwrap().unwrap(), first);
    }
}

#[test]
fn a_damaged_last_value_is_noticed_and_never_guessed() {
    let temp = Temp::new("damaged");
    let fake = Fake::new();
    for settings in [
        Settings::new(&temp.0.join("folder")),
        settings(&fake, &temp, "damaged"),
    ] {
        let setup = Setup::new(settings).unwrap();
        let own = setup.own("limits").unwrap();
        let log = own.values("in.example", "main").unwrap();
        log.change(0, "Ann", "trial", "one").unwrap();
        log.change(1, "Ann", "trial", "two").unwrap();
        own.replace("values/in.example/main/2", b"cut").unwrap();
        assert_eq!(log.read(2).unwrap_err().kind(), io::ErrorKind::InvalidData);
        assert_eq!(log.latest().unwrap_err().kind(), io::ErrorKind::InvalidData);
        assert_eq!(
            log.change(2, "Ann", "guess", "three").unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        assert_eq!(log.read(3).unwrap(), None);
        let hint = own.values("in.example", "beta").unwrap();
        hint.change(0, "Ann", "trial", "one").unwrap();
        own.replace("values/in.example/beta/latest", b"01").unwrap();
        assert_eq!(
            hint.latest().unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        own.replace("values/in.example/beta/latest", b"3").unwrap();
        assert_eq!(
            hint.latest().unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
    }
}

#[test]
fn a_writer_that_died_before_updating_latest_is_found() {
    let temp = Temp::new("crashed-writer");
    let fake = Fake::new();
    for settings in [
        Settings::new(&temp.0.join("folder")),
        settings(&fake, &temp, "crashed-writer"),
    ] {
        let setup = Setup::new(settings).unwrap();
        let own = setup.own("limits").unwrap();
        let log = own.values("in.example", "main").unwrap();
        let first = log.change(0, "Ann", "trial", "one").unwrap();
        own.remove("values/in.example/main/latest").unwrap();
        assert_eq!(log.latest().unwrap().unwrap(), first);
        let second = log.change(first.seen, "Ben", "test", "second").unwrap();
        own.replace("values/in.example/main/latest", b"1").unwrap();
        assert_eq!(log.latest().unwrap().unwrap(), second);
        let third = log.change(second.seen, "Cy", "test", "third").unwrap();
        assert_eq!(log.latest().unwrap().unwrap(), third);
    }
}

#[test]
fn the_program_makes_a_folder_and_checks_it() {
    let temp = Temp::new("program");
    let home = temp.0.join("home");
    let at = home.to_str().unwrap();
    assert!(
        crate::serve::dispatch(&["check", at], &[])
            .unwrap_err()
            .contains("isn't the folder of a server")
    );
    crate::serve::dispatch(&["new", at], &[]).unwrap();
    assert!(
        crate::serve::dispatch(&["new", at], &[])
            .unwrap_err()
            .contains("is there already")
    );
    crate::serve::dispatch(&["check", at], &[]).unwrap();
    assert_eq!(Settings::read(&home).unwrap().listen.port(), 8087);
}

#[test]
fn two_channels_never_share_a_folder() {
    let temp = Temp::new("channel-folders");
    let setup = Setup::new(Settings::new(&temp.0)).unwrap();
    let own = setup.own("limits").unwrap();
    let slash = own.values("in.example", "a/b").unwrap();
    let dot = own.values("in.example", "a.b").unwrap();
    slash.change(0, "Ann", "trial", "one").unwrap();
    assert_eq!(dot.latest().unwrap(), None);
    let main = own.values("in.example", "main").unwrap();
    let preview = own.values("in.example", "preview/main").unwrap();
    main.change(0, "Ann", "trial", "one").unwrap();
    assert_eq!(preview.latest().unwrap(), None);
}

fn http(address: std::net::SocketAddr, request: &str) -> String {
    use std::io::{Read, Write};
    let mut stream = std::net::TcpStream::connect(address).unwrap();
    stream.write_all(request.as_bytes()).unwrap();
    let mut all = String::new();
    stream.read_to_string(&mut all).unwrap();
    all
}

#[test]
fn a_login_works_over_http_and_is_read_again_when_it_changes() {
    let temp = Temp::new("logins-http");
    let home = temp.0.join("home");
    crate::new(&home).unwrap();
    let full = crate::logins::make_login(&home, "ann", &[]).unwrap();
    let stop_only = crate::logins::make_login(&home, "ben", &["--may", "stop"]).unwrap();
    let limited = crate::logins::make_login(
        &home,
        "cy",
        &[
            "--app",
            "in.example",
            "--channel",
            "main",
            "--may",
            "state,share,stop",
        ],
    )
    .unwrap();
    let mut settings = Settings::read(&home).unwrap();
    settings.listen = "127.0.0.1:0".parse().unwrap();
    let setup = Setup::new(settings).unwrap();
    let running = setup
        .build(&[&logins])
        .unwrap()
        .start("127.0.0.1:0")
        .unwrap();
    let address = running.address;
    let ask = |token: &str| {
        http(
            address,
            &format!(
                "GET /v1/state HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer {token}\r\nConnection: close\r\n\r\n"
            ),
        )
    };
    assert!(ask(&full).starts_with("HTTP/1.1 200 "));
    assert!(ask(&limited).starts_with("HTTP/1.1 200 "));
    assert!(ask(&stop_only).starts_with("HTTP/1.1 403 "));
    let wrong_name = ask("nobody:0000000000000000000000000000000000000000000000000000000000000000");
    let wrong_secret = ask("ann:0000000000000000000000000000000000000000000000000000000000000000");
    let empty = ask("ann:");
    assert!(wrong_name.starts_with("HTTP/1.1 401 "));
    assert_eq!(wrong_name, wrong_secret);
    assert_eq!(wrong_name, empty);
    // A login taken away while the server runs stops at the next request.
    crate::logins::command_logout(&home, "ann").unwrap();
    assert!(ask(&full).starts_with("HTTP/1.1 401 "));
    assert!(ask(&limited).starts_with("HTTP/1.1 200 "));
    // A half-written file keeps the last good logins.
    let path = home.join("logins");
    let was = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, "broken").unwrap();
    assert!(ask(&limited).starts_with("HTTP/1.1 200 "));
    std::fs::write(&path, &was).unwrap();
    let new = crate::logins::make_login(&home, "dee", &["--app", "in.example", "--may", "state"])
        .unwrap();
    assert!(ask(&new).starts_with("HTTP/1.1 200 "));
    // A limit is real over HTTP too: `dee` has only state, and only for `in.example`.
    let body = r#"{"seen":1,"channel":"main","command":"stop"}"#;
    let change = http(
        address,
        &format!(
            "POST /v1/change/in.example HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer {new}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        ),
    );
    assert!(change.starts_with("HTTP/1.1 403 "), "{change}");
    running.stop();
}

#[test]
fn the_preview_page_is_plain_strict_and_forgets_ended_previews() {
    use drip_engine::release::{File, Key, List, sha256};
    use drip_release::{Keys, Listed, Slip, Went};
    use drip_server_core::{Action, Core, Delivery, Folder, Part};
    use std::sync::atomic::{AtomicU64, Ordering};

    let temp = Temp::new("preview-page");
    let keys = Keys::new(&temp.0.join("keys"));
    keys.make_unprotected().unwrap();
    let first = keys.first_public().unwrap();
    let second = keys.second_public().unwrap();
    let now = Arc::new(AtomicU64::new(1_800_000_000));
    let clock = now.clone();
    let core = Arc::new(
        Core::open_with_clock(
            Box::new(Folder::new(&temp.0.join("store")).unwrap()),
            move || clock.load(Ordering::SeqCst),
        )
        .unwrap(),
    );
    let app = "in.example";
    let key = Key {
        turn: 0,
        public: first,
    };
    let owner = core
        .context(
            "owner",
            &["*"],
            &["*"],
            &[
                Action::Register,
                Action::Put,
                Action::Release,
                Action::Preview,
                Action::State,
                Action::Stop,
                Action::Advance,
            ],
        )
        .unwrap();
    let seen = owner.register(app, key.clone(), second).unwrap().seen;
    let module = drip_code::encode(&drip_code::Module {
        ints: vec![1],
        ..Default::default()
    });
    let file = File {
        name: sha256(&module),
        size: module.len() as u32,
    };
    let make_list = |number: u64, preview: Option<&str>| {
        let mut list = List {
            app: app.into(),
            number,
            made_at: 1_800_000_000,
            key: key.clone(),
            files: vec![file],
            preview: preview.map(String::from),
            ..Default::default()
        };
        list.made_for = list.short_name();
        list
    };
    // Release 1 is the build in the store, so later over-the-air lists have a build to compare with.
    let build = make_list(1, None);
    let build_bytes = build.encode().unwrap();
    let build_name = sha256(&build_bytes);
    let engine = b"engine\n".to_vec();
    let engine_name = sha256(&engine);
    let build_slip = Slip {
        app: app.into(),
        number: 1,
        version: "1.0".into(),
        at: 1_800_000_000,
        by: "Ann".into(),
        lists: vec![Listed {
            list: build_name,
            went: Went::Inside,
        }],
        build: Some((1, build_name, engine_name)),
        ..Slip::default()
    };
    let signed_build = keys.signed(None, build_slip.encode().as_bytes()).unwrap();
    owner.put(app, Part::File(file.name), &module).unwrap();
    owner
        .put(app, Part::Paper(build_name), &build_bytes)
        .unwrap();
    owner.put(app, Part::Paper(engine_name), &engine).unwrap();
    let first = owner
        .release(app, seen, &signed_build, Delivery::Default)
        .unwrap();
    // Release 2 is a preview for the same build.
    let list = make_list(2, Some("test"));
    let list_bytes = list.encode().unwrap();
    let list_name = sha256(&list_bytes);
    let signed_list = keys.signed(None, &list_bytes).unwrap();
    let signed_list_name = sha256(&signed_list);
    let slip = Slip {
        app: app.into(),
        number: 2,
        version: "1.1".into(),
        at: 1_800_000_000,
        by: "Ann".into(),
        after: Some(sha256(&signed_build)),
        preview: Some("test".into()),
        lists: vec![Listed {
            list: list_name,
            went: Went::Air(signed_list_name),
        }],
        ..Slip::default()
    };
    let signed_slip = keys.signed(None, slip.encode().as_bytes()).unwrap();
    owner
        .put(app, Part::Paper(signed_list_name), &signed_list)
        .unwrap();
    let got = owner
        .release(app, first.seen, &signed_slip, Delivery::Preview(3600))
        .unwrap();
    assert_eq!(got.seen, first.seen + 1);

    let home = temp.0.join("home");
    crate::new(&home).unwrap();
    let mut settings = Settings::read(&home).unwrap();
    settings.store = temp.0.join("store");
    settings.listen = "127.0.0.1:0".parse().unwrap();
    let setup = Setup::with_core(settings, core.clone()).unwrap();
    let running = setup
        .build(&[&previews])
        .unwrap()
        .start("127.0.0.1:0")
        .unwrap();
    let address = running.address;
    let get = |path: &str| {
        http(
            address,
            &format!("GET {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n"),
        )
    };
    let page = get("/ext/preview/in.example/test");
    assert!(page.starts_with("HTTP/1.1 200 "), "{page}");
    assert!(
        page.contains("Content-Security-Policy: default-src 'none'"),
        "{page}"
    );
    assert!(page.contains("Cache-Control: no-store"), "{page}");
    assert!(!page.contains("<script"), "{page}");
    assert!(page.contains("in.example://preview/test"), "{page}");
    assert!(page.contains("Ends on "), "{page}");
    let missing = get("/ext/preview/in.example/never-was");
    assert!(missing.starts_with("HTTP/1.1 404 "), "{missing}");
    let post = http(
        address,
        "POST /ext/preview/in.example/test HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n",
    );
    assert!(post.starts_with("HTTP/1.1 405 "), "{post}");
    now.store(1_800_000_000 + 3601, Ordering::SeqCst);
    core.repair(app).unwrap();
    let ended = get("/ext/preview/in.example/test");
    assert!(ended.starts_with("HTTP/1.1 404 "), "{ended}");
    assert_eq!(
        ended.split_once("\r\n\r\n").unwrap().1,
        missing.split_once("\r\n\r\n").unwrap().1
    );
    running.stop();
}

#[test]
fn the_report_shows_release_channel_and_day_but_only_what_the_login_may_see() {
    use drip_server_core::Folder;
    use std::sync::atomic::AtomicU64;

    let temp = Temp::new("report");
    let home = temp.0.join("home");
    crate::new(&home).unwrap();
    let now = Arc::new(AtomicU64::new(1_800_000_000));
    let clock = now.clone();
    let core = Arc::new(
        Core::open_with_clock(
            Box::new(Folder::new(&temp.0.join("store")).unwrap()),
            move || clock.load(Ordering::SeqCst),
        )
        .unwrap(),
    );
    let (keys, key) = test_keys(&temp);
    let app = "in.example";
    let seen = test_owner(&core)
        .register(app, key.clone(), keys.second_public().unwrap())
        .unwrap()
        .seen;
    let (seen, build_slip) = publish_build(&core, &keys, app, &key, seen);
    let _ = publish_air(
        &core,
        &keys,
        app,
        &key,
        seen,
        2,
        build_slip,
        None,
        drip_server_core::Delivery::Default,
    );
    test_owner(&core)
        .change(
            app,
            test_seen(&core, app),
            "beta",
            drip_server_core::Command::Create,
            "test",
        )
        .unwrap();
    let mut settings = Settings::read(&home).unwrap();
    settings.store = temp.0.join("store");
    settings.listen = "127.0.0.1:0".parse().unwrap();
    let setup = Setup::with_core(settings, core.clone()).unwrap();
    // The counts part only needs the public interface and Setup.
    let running = setup
        .build(&[&logins, &counts])
        .unwrap()
        .start("127.0.0.1:0")
        .unwrap();
    let address = running.address;
    let day = &drip_release::when(1_800_000_000)[..10];
    let main = format!(
        "drip counts 1\nmsg 0000000000000001\napp {app}\nrelease 1\nchannel main\nday {day}\nid {:032x}\nid_source random\nstarts 4\nbad 1\nbug_starts 1\ncrashes 0\ncut 1\nmem_warn 1\nmem_lower 2\nmem_peak 32 2\nbug 1 Memory 3:7 0:2\n",
        1
    );
    let beta = format!(
        "drip counts 1\nmsg 0000000000000002\napp {app}\nrelease 1\nchannel beta\nday {day}\nid {:032x}\nid_source random\nstarts 9\nbad 0\nbug_starts 0\ncrashes 0\n",
        2
    );
    for body in [&main, &beta] {
        let answer = api(
            address,
            "POST",
            &format!("/ext/counts/{app}"),
            "",
            "text/plain",
            body,
        );
        assert!(answer.starts_with("HTTP/1.1 200 "), "{answer}");
    }
    let all = crate::logins::make_login(&home, "all", &["--app", app, "--may", "state"]).unwrap();
    let one = crate::logins::make_login(
        &home,
        "one",
        &["--app", app, "--channel", "main", "--may", "state"],
    )
    .unwrap();
    assert!(
        api(address, "GET", &format!("/ext/counts/{app}"), "", "", "").starts_with("HTTP/1.1 401 ")
    );
    let whole = api(address, "GET", &format!("/ext/counts/{app}"), &all, "", "");
    assert!(whole.starts_with("HTTP/1.1 200 "), "{whole}");
    assert!(whole.contains("\"channel\":\"main\""), "{whole}");
    assert!(whole.contains("\"channel\":\"beta\""), "{whole}");
    assert!(whole.contains("\"starts\":4"), "{whole}");
    assert!(whole.contains("\"bad_starts\":1"), "{whole}");
    assert!(whole.contains("\"Memory 3:7 0:2\""), "{whole}");
    let limited = api(address, "GET", &format!("/ext/counts/{app}"), &one, "", "");
    assert!(limited.starts_with("HTTP/1.1 200 "), "{limited}");
    assert!(limited.contains("\"channel\":\"main\""), "{limited}");
    assert!(!limited.contains("beta"), "{limited}");
    assert!(limited.contains("\"starts\":4"), "{limited}");
    assert!(!limited.contains("\"starts\":13"), "{limited}");
    assert!(!limited.contains("\"starts\":9"), "{limited}");
    assert!(limited.contains("\"phones\":1"), "{limited}");
    assert!(limited.contains("\"phones_by_day\":[{"), "{limited}");
    // A login without State, or for another app, is refused.
    let other = crate::logins::make_login(
        &home,
        "other",
        &["--app", app, "--channel", "main", "--may", "stop"],
    )
    .unwrap();
    assert!(
        api(
            address,
            "GET",
            &format!("/ext/counts/{app}"),
            &other,
            "",
            ""
        )
        .starts_with("HTTP/1.1 403 ")
    );
    let elsewhere =
        crate::logins::make_login(&home, "elsewhere", &["--app", "in.other", "--may", "state"])
            .unwrap();
    assert!(
        api(
            address,
            "GET",
            &format!("/ext/counts/{app}"),
            &elsewhere,
            "",
            ""
        )
        .starts_with("HTTP/1.1 403 ")
    );
    // Unknown apps are 404 for a login that may see every app, and the route
    // accepts no larger body than 4 KiB.
    let everywhere = crate::logins::make_login(&home, "everywhere", &["--may", "state"]).unwrap();
    let unknown = api(
        address,
        "GET",
        "/ext/counts/in.unknown",
        &everywhere,
        "",
        "",
    );
    assert!(unknown.starts_with("HTTP/1.1 404 "), "{unknown}");
    let big = api(
        address,
        "POST",
        &format!("/ext/counts/{app}"),
        "",
        "text/plain",
        &"x".repeat(4097),
    );
    assert!(big.starts_with("HTTP/1.1 413 "), "{big}");
    running.stop();
}

fn counts_body(app: &str, day: &str, msg: u64, id: &str, source: &str) -> String {
    format!(
        "drip counts 1\nmsg {msg:016x}\napp {app}\nbuild 1f0c2a9b4e8d7c6a\nrelease 1\nchannel main\nday {day}\nid {id}\nid_source {source}\nstarts 2\nbad 1\nbug_starts 1\ncrashes 0\ncut 1\nmem_warn 1\nmem_peak 32 1\nbug 1 Range 3:7 0:2\n"
    )
}

fn counts_test_server(
    temp: &Temp,
    name: &str,
    handler: impl Fn(&crate::Message) + Send + Sync + 'static,
) -> (
    std::net::SocketAddr,
    drip_server_core::Running,
    Arc<std::sync::atomic::AtomicU64>,
) {
    use drip_server_core::Folder;
    use std::sync::atomic::AtomicU64;
    let home = temp.0.join(format!("{name}-home"));
    crate::new(&home).unwrap();
    let now = Arc::new(AtomicU64::new(1_800_000_000));
    let clock = now.clone();
    let core = Arc::new(
        Core::open_with_clock(
            Box::new(Folder::new(&temp.0.join(format!("{name}-store"))).unwrap()),
            move || clock.load(Ordering::SeqCst),
        )
        .unwrap(),
    );
    let (keys, key) = test_keys(temp);
    let app = "in.example";
    let second = keys.second_public().unwrap();
    let seen = test_owner(&core)
        .register(app, key.clone(), second)
        .unwrap()
        .seen;
    let _ = publish_build(&core, &keys, app, &key, seen);
    let mut settings = Settings::read(&home).unwrap();
    settings.store = temp.0.join(format!("{name}-store"));
    settings.listen = "127.0.0.1:0".parse().unwrap();
    let setup = Setup::with_core(settings, core.clone()).unwrap();
    let running = setup
        .build(&[&counts_with(move |message| handler(message))])
        .unwrap()
        .start("127.0.0.1:0")
        .unwrap();
    let address = running.address;
    (address, running, now)
}

#[test]
fn counts_with_hands_an_own_id_message_to_the_function_after_the_answer() {
    use std::sync::mpsc;
    let temp = Temp::new("counts-with");
    let (tx, rx) = mpsc::channel();
    let tx = Arc::new(Mutex::new(tx));
    let (address, running, _) = counts_test_server(&temp, "hand", move |message: &Message| {
        let _ = tx.lock().unwrap().send(message.clone());
    });
    let app = "in.example";
    let day = "2027-01-15";
    let body = counts_body(app, day, 1, "shop-42", "own");
    let answer = api(
        address,
        "POST",
        &format!("/ext/counts/{app}"),
        "",
        "text/plain",
        &body,
    );
    assert!(answer.starts_with("HTTP/1.1 200 "), "{answer}");
    let got = rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap();
    assert_eq!(got.app, app);
    assert_eq!(got.id, "shop-42");
    assert_eq!(got.release, 1);
    assert_eq!(got.channel, "main");
    assert_eq!(got.day, day);
    assert_eq!(got.starts, 2);
    assert_eq!(got.bad, 1);
    assert_eq!(got.bug_starts, 1);
    assert_eq!(got.cut, 1);
    assert_eq!(got.mem_warn, 1);
    assert_eq!(got.mem_peak_32, 1);
    assert_eq!(got.bugs[&"Range 3:7 0:2".to_string()], 1);
    // Repeating the same message counts once and does not call the function again.
    let again = api(
        address,
        "POST",
        &format!("/ext/counts/{app}"),
        "",
        "text/plain",
        &body,
    );
    assert!(again.starts_with("HTTP/1.1 200 "), "{again}");
    assert!(
        rx.recv_timeout(std::time::Duration::from_millis(150))
            .is_err()
    );
    // A random id is not handed on.
    let random = counts_body(app, day, 2, "8f3a1c09e4b27d65a1c3e5f7092b4d68", "random");
    let answer = api(
        address,
        "POST",
        &format!("/ext/counts/{app}"),
        "",
        "text/plain",
        &random,
    );
    assert!(answer.starts_with("HTTP/1.1 200 "), "{answer}");
    assert!(
        rx.recv_timeout(std::time::Duration::from_millis(150))
            .is_err()
    );
    running.stop();
}

#[test]
fn a_panicking_or_hanging_counts_function_neither_holds_up_nor_breaks_taking() {
    use std::sync::atomic::AtomicBool;
    use std::time::{Duration, Instant};
    let temp = Temp::new("counts-bad-handler");
    let started = Arc::new(AtomicBool::new(false));
    let release = Arc::new((Mutex::new(false), std::sync::Condvar::new()));
    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let started_in = started.clone();
    let release_in = release.clone();
    let seen_in = seen.clone();
    let (address, running, _) = counts_test_server(&temp, "bad", move |message| {
        seen_in.lock().unwrap().push(message.id.clone());
        match message.id.as_str() {
            "boom" => panic!("the developer's function failed"),
            "hang" => {
                started_in.store(true, Ordering::SeqCst);
                let (lock, wait) = &*release_in;
                let mut released = lock.lock().unwrap();
                while !*released {
                    released = wait.wait(released).unwrap();
                }
            }
            _ => {}
        }
    });
    let app = "in.example";
    let day = "2027-01-15";
    let post = |msg: u64, id: &str| {
        let body = counts_body(app, day, msg, id, "own");
        api(
            address,
            "POST",
            &format!("/ext/counts/{app}"),
            "",
            "text/plain",
            &body,
        )
    };
    // A panic in the function doesn't disturb the answer, the server or the worker.
    let before = Instant::now();
    let answer = post(1, "boom");
    assert!(answer.starts_with("HTTP/1.1 200 "), "{answer}");
    assert!(before.elapsed() < Duration::from_secs(2));
    let answer = post(3, "ok");
    assert!(answer.starts_with("HTTP/1.1 200 "), "{answer}");
    for _ in 0..200 {
        if seen.lock().unwrap().contains(&"ok".to_string()) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        seen.lock().unwrap().contains(&"ok".to_string()),
        "the worker stopped after a panic"
    );
    // A hanging function doesn't hold up the answer or the next message's taking.
    let before = Instant::now();
    let answer = post(2, "hang");
    assert!(answer.starts_with("HTTP/1.1 200 "), "{answer}");
    assert!(
        before.elapsed() < Duration::from_secs(2),
        "the answer waited"
    );
    for _ in 0..200 {
        if started.load(Ordering::SeqCst) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(started.load(Ordering::SeqCst), "the hanging function began");
    let before = Instant::now();
    let answer = post(4, "later");
    assert!(answer.starts_with("HTTP/1.1 200 "), "{answer}");
    assert!(
        before.elapsed() < Duration::from_secs(2),
        "taking waited for the hanging function"
    );
    assert!(!seen.lock().unwrap().contains(&"later".to_string()));
    {
        let (lock, wait) = &*release;
        *lock.lock().unwrap() = true;
        wait.notify_all();
    }
    for _ in 0..200 {
        if seen.lock().unwrap().contains(&"later".to_string()) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        seen.lock().unwrap().contains(&"later".to_string()),
        "the worker didn't go on after the function returned"
    );
    running.stop();
}

fn take_counts(
    counts: &crate::counts::Counts,
    now: u64,
    app: &str,
    release: u64,
    phones: std::ops::Range<u64>,
    starts: u64,
    bad: u64,
) {
    let day = &drip_release::when(now)[..10];
    for phone in phones {
        let msg = (release << 32) | phone;
        let body = format!(
            "drip counts 1\nmsg {msg:016x}\napp {app}\nrelease {release}\nday {day}\nid {phone:032x}\nid_source random\nstarts {starts}\nbad {bad}\nbug_starts {bad}\ncrashes 0\n"
        );
        counts.take(app, body.as_bytes(), now, |_, _| true).unwrap();
    }
}

fn bad_counts(counts: &crate::counts::Counts, now: u64, app: &str) {
    // Release 1 had 10 bad starts in 1000; release 2 has 16 in 416 from 5 phones.
    take_counts(counts, now, app, 1, 0..99, 10, 0);
    take_counts(counts, now, app, 1, 99..100, 10, 10);
    take_counts(counts, now, app, 2, 0..99, 4, 0);
    take_counts(counts, now, app, 2, 99..100, 4, 4);
}

#[test]
fn a_stopping_rule_changes_while_running_and_a_person_wins() {
    use drip_server_core::{Action, Command, Folder, Kind, Rollout};
    use std::sync::atomic::AtomicU64;

    let temp = Temp::new("stop-bad-running");
    let home = temp.0.join("home");
    crate::new(&home).unwrap();
    let now = Arc::new(AtomicU64::new(NOW));
    let clock = now.clone();
    let store_path = temp.0.join("store");
    let core = Arc::new(
        Core::open_with_clock(Box::new(Folder::new(&store_path).unwrap()), move || {
            clock.load(Ordering::SeqCst)
        })
        .unwrap(),
    );
    let (keys, key) = test_keys(&temp);
    let app = "in.example";
    let seen = test_owner(&core)
        .register(app, key.clone(), keys.second_public().unwrap())
        .unwrap()
        .seen;
    let (seen, build_slip) = publish_build(&core, &keys, app, &key, seen);
    let rollout = Rollout::decode("10").unwrap();
    publish_air(
        &core,
        &keys,
        app,
        &key,
        seen,
        2,
        build_slip,
        None,
        drip_server_core::Delivery::With(rollout),
    );
    let mut settings = Settings::read(&home).unwrap();
    settings.store = store_path;
    settings.listen = "127.0.0.1:0".parse().unwrap();
    let setup = Setup::with_core(settings, core.clone()).unwrap();
    let live_counts = setup.counts_with(None).unwrap();
    let own = setup.own("stop_bad").unwrap();
    let job = core
        .context(
            "the counts",
            &["*"],
            &["*"],
            &[Action::State, Action::Stop, Action::Revert],
        )
        .unwrap();
    bad_counts(&live_counts, NOW, app);
    now.store(NOW + 86_400, Ordering::SeqCst);
    let ops = crate::logins::make_login(
        &home,
        "ops",
        &["--app", app, "--channel", "main", "--may", "state,stop"],
    )
    .unwrap();
    let running = setup
        .build(&[&logins, &counts, &stop_bad])
        .unwrap()
        .start("127.0.0.1:0")
        .unwrap();
    let address = running.address;
    let get = |token: &str| {
        api(
            address,
            "GET",
            &format!("/ext/stop_bad/{app}/main"),
            token,
            "",
            "",
        )
    };
    let post = |token: &str, body: &str| {
        api(
            address,
            "POST",
            &format!("/ext/stop_bad/{app}/main"),
            token,
            "application/json",
            body,
        )
    };
    let initial = get(&ops);
    assert!(initial.starts_with("HTTP/1.1 200 "), "{initial}");
    assert!(initial.contains("\"seen\":0"), "{initial}");
    assert!(initial.contains("\"rule\":\"off\""), "{initial}");
    assert!(initial.contains("\"take_back\":false"), "{initial}");
    let start = test_owner(&core).events(app, None, 100).unwrap().next;
    crate::stop_bad::look(&job, &own, &live_counts, &Default::default());
    assert_eq!(
        test_channel(&core, app, "main")
            .going
            .as_ref()
            .unwrap()
            .release,
        2
    );
    let body = r#"{"seen":0,"rule":"on","take_back":false,"reason":"watch release 2"}"#;
    let changed = post(&ops, body);
    assert!(changed.starts_with("HTTP/1.1 200 "), "{changed}");
    assert!(changed.contains("\"seen\":1"), "{changed}");
    assert!(changed.contains("\"rule\":\"2% 2x from 200\""), "{changed}");
    let shown = get(&ops);
    assert!(shown.contains("\"who\":\"ops\""), "{shown}");
    assert!(shown.contains("\"reason\":\"watch release 2\""), "{shown}");
    // The counts are not bad enough yet.
    crate::stop_bad::look(&job, &own, &live_counts, &Default::default());
    assert_eq!(
        test_channel(&core, app, "main")
            .going
            .as_ref()
            .unwrap()
            .release,
        2
    );
    // Four more phones have trouble, and the running server stops it without a restart.
    take_counts(&live_counts, NOW, app, 2, 100..104, 4, 3);
    crate::stop_bad::look(&job, &own, &live_counts, &Default::default());
    assert!(
        test_channel(&core, app, "main").going.is_none(),
        "the running server didn't stop the bad release"
    );
    let channel = test_channel(&core, app, "main");
    assert_eq!(channel.at(), 1);
    assert!(channel.stopped.contains(&2));
    let page = test_owner(&core).events(app, Some(&start), 256).unwrap();
    let stopped_events: Vec<_> = page
        .items
        .iter()
        .filter(|event| {
            event.by == "the counts"
                && event.release == Some(2)
                && matches!(event.kind, Kind::Stopped)
        })
        .collect();
    assert_eq!(stopped_events.len(), 1, "{:?}", page.items);
    assert_eq!(stopped_events[0].channel.as_deref(), Some("main"));
    assert!(
        stopped_events[0]
            .reason
            .contains("16 of 416 starts were bad"),
        "{}",
        stopped_events[0].reason
    );
    // A person who lets it go on wins: it isn't stopped by itself again.
    let now_seen = test_seen(&core, app);
    test_owner(&core)
        .change(
            app,
            now_seen,
            "main",
            Command::Give {
                release: 2,
                rollout: Rollout::decode("50").unwrap(),
            },
            "let it go on",
        )
        .unwrap();
    take_counts(&live_counts, NOW, app, 2, 200..205, 4, 4);
    crate::stop_bad::look(&job, &own, &live_counts, &Default::default());
    assert_eq!(
        test_channel(&core, app, "main")
            .going
            .as_ref()
            .unwrap()
            .release,
        2
    );
    let page = test_owner(&core).events(app, Some(&start), 256).unwrap();
    assert_eq!(
        page.items
            .iter()
            .filter(|event| {
                event.by == "the counts"
                    && event.release == Some(2)
                    && matches!(event.kind, Kind::Stopped | Kind::Reverted)
            })
            .count(),
        1
    );
    running.stop();
}

#[test]
fn a_stopping_rule_can_take_a_bad_release_back_when_somebody_may_revert() {
    use drip_server_core::{Action, Folder, Kind, Rollout};
    use std::sync::atomic::AtomicU64;

    let temp = Temp::new("stop-bad-take-back");
    let home = temp.0.join("home");
    crate::new(&home).unwrap();
    let now = Arc::new(AtomicU64::new(NOW));
    let clock = now.clone();
    let store_path = temp.0.join("store");
    let core = Arc::new(
        Core::open_with_clock(Box::new(Folder::new(&store_path).unwrap()), move || {
            clock.load(Ordering::SeqCst)
        })
        .unwrap(),
    );
    let (keys, key) = test_keys(&temp);
    let app = "in.example";
    let seen = test_owner(&core)
        .register(app, key.clone(), keys.second_public().unwrap())
        .unwrap()
        .seen;
    let (seen, build_slip) = publish_build(&core, &keys, app, &key, seen);
    let rollout = Rollout::decode("10").unwrap();
    publish_air_with_back(
        &core,
        &keys,
        app,
        &key,
        seen,
        2,
        build_slip,
        1,
        drip_server_core::Delivery::With(rollout),
    );
    let mut settings = Settings::read(&home).unwrap();
    settings.store = store_path;
    settings.listen = "127.0.0.1:0".parse().unwrap();
    let setup = Setup::with_core(settings, core.clone()).unwrap();
    let live_counts = setup.counts_with(None).unwrap();
    let own = setup.own("stop_bad").unwrap();
    let job = core
        .context(
            "the counts",
            &["*"],
            &["*"],
            &[Action::State, Action::Stop, Action::Revert],
        )
        .unwrap();
    bad_counts(&live_counts, NOW, app);
    take_counts(&live_counts, NOW, app, 2, 100..104, 4, 3);
    now.store(NOW + 86_400, Ordering::SeqCst);
    let ops = crate::logins::make_login(
        &home,
        "ops",
        &["--app", app, "--channel", "main", "--may", "state,stop"],
    )
    .unwrap();
    let boss =
        crate::logins::make_login(&home, "boss", &["--app", app, "--may", "state,stop,revert"])
            .unwrap();
    let running = setup
        .build(&[&logins, &counts, &stop_bad])
        .unwrap()
        .start("127.0.0.1:0")
        .unwrap();
    let address = running.address;
    let post = |token: &str, body: &str| {
        api(
            address,
            "POST",
            &format!("/ext/stop_bad/{app}/main"),
            token,
            "application/json",
            body,
        )
    };
    let start = test_owner(&core).events(app, None, 100).unwrap().next;
    // take_back needs Revert.
    let refused = post(
        &ops,
        r#"{"seen":0,"rule":"on","take_back":true,"reason":"watch release 2"}"#,
    );
    assert!(refused.starts_with("HTTP/1.1 403 "), "{refused}");
    let changed = post(
        &boss,
        r#"{"seen":0,"rule":"on","take_back":true,"reason":"watch release 2"}"#,
    );
    assert!(changed.starts_with("HTTP/1.1 200 "), "{changed}");
    assert!(changed.contains("\"take_back\":true"), "{changed}");
    crate::stop_bad::look(&job, &own, &live_counts, &Default::default());
    let channel = test_channel(&core, app, "main");
    assert_eq!(
        channel.back_from,
        Some(2),
        "the bad release wasn't taken back"
    );
    assert_eq!(channel.at(), 1);
    assert_eq!(channel.back_from, Some(2));
    let page = test_owner(&core).events(app, Some(&start), 256).unwrap();
    let reverted_events: Vec<_> = page
        .items
        .iter()
        .filter(|event| {
            event.by == "the counts"
                && event.release == Some(2)
                && matches!(event.kind, Kind::Reverted)
        })
        .collect();
    assert_eq!(reverted_events.len(), 1, "{:?}", page.items);
    assert!(reverted_events[0].reason.contains("starts were bad"));
    running.stop();
}

#[test]
fn two_servers_on_one_store_stop_a_bad_release_once() {
    use drip_server_core::{Action, Folder, Kind, Rollout};
    use std::sync::atomic::AtomicU64;
    use std::time::Duration;

    let temp = Temp::new("stop-bad-two");
    let home = temp.0.join("home");
    crate::new(&home).unwrap();
    let now = Arc::new(AtomicU64::new(NOW));
    let store_path = temp.0.join("store");
    let open = |clock: Arc<AtomicU64>| {
        Arc::new(
            Core::open_with_clock(Box::new(Folder::new(&store_path).unwrap()), move || {
                clock.load(Ordering::SeqCst)
            })
            .unwrap(),
        )
    };
    let core1 = open(now.clone());
    let core2 = open(now.clone());
    let (keys, key) = test_keys(&temp);
    let app = "in.example";
    let seen = test_owner(&core1)
        .register(app, key.clone(), keys.second_public().unwrap())
        .unwrap()
        .seen;
    let (seen, build_slip) = publish_build(&core1, &keys, app, &key, seen);
    let rollout = Rollout::decode("10").unwrap();
    publish_air(
        &core1,
        &keys,
        app,
        &key,
        seen,
        2,
        build_slip,
        None,
        drip_server_core::Delivery::With(rollout),
    );
    let mut settings = Settings::read(&home).unwrap();
    settings.store = store_path;
    settings.listen = "127.0.0.1:0".parse().unwrap();
    settings.look = Duration::from_secs(3600);
    let setup1 = Setup::with_core(settings.clone(), core1.clone()).unwrap();
    let setup2 = Setup::with_core(settings, core2.clone()).unwrap();
    let counts1 = setup1.counts_with(None).unwrap();
    let counts2 = setup2.counts_with(None).unwrap();
    bad_counts(&counts1, NOW, app);
    bad_counts(&counts2, NOW, app);
    take_counts(&counts1, NOW, app, 2, 100..104, 4, 3);
    take_counts(&counts2, NOW, app, 2, 100..104, 4, 3);
    now.store(NOW + 86_400, Ordering::SeqCst);
    let own1 = setup1.own("stop_bad").unwrap();
    let own2 = setup2.own("stop_bad").unwrap();
    setup1
        .own("stop_bad")
        .unwrap()
        .values(app, "main")
        .unwrap()
        .change(0, "ann", "test", "rule on\ntake_back false")
        .unwrap();
    let start = test_owner(&core1).events(app, None, 100).unwrap().next;
    let before = test_seen(&core1, app);
    let actions = [Action::State, Action::Stop, Action::Revert];
    let barrier = std::sync::Barrier::new(2);
    std::thread::scope(|scope| {
        for (core, own, counts) in [
            (core1.clone(), &own1, &counts1),
            (core2.clone(), &own2, &counts2),
        ] {
            let barrier = &barrier;
            scope.spawn(move || {
                let caller = core
                    .context("the counts", &["*"], &["*"], &actions)
                    .unwrap();
                barrier.wait();
                crate::stop_bad::look(&caller, own, counts.as_ref(), &Default::default());
            });
        }
    });
    let channel = test_channel(&core1, app, "main");
    assert!(channel.going.is_none(), "the bad release was not stopped");
    assert_eq!(test_seen(&core1, app), before + 1);
    let page = test_owner(&core1).events(app, Some(&start), 256).unwrap();
    assert_eq!(
        page.items
            .iter()
            .filter(|event| {
                event.by == "the counts"
                    && event.release == Some(2)
                    && matches!(event.kind, Kind::Stopped)
            })
            .count(),
        1,
        "{:?}",
        page.items
    );
    let _ = Duration::from_millis(0);
}

#[test]
fn stop_bad_needs_state_to_read_and_stop_to_change_and_revert_for_take_back() {
    use drip_server_core::Folder;
    use std::sync::atomic::AtomicU64;

    let temp = Temp::new("stop-bad-rights");
    let home = temp.0.join("home");
    crate::new(&home).unwrap();
    let now = Arc::new(AtomicU64::new(NOW));
    let clock = now.clone();
    let store_path = temp.0.join("store");
    let core = Arc::new(
        Core::open_with_clock(Box::new(Folder::new(&store_path).unwrap()), move || {
            clock.load(Ordering::SeqCst)
        })
        .unwrap(),
    );
    let (keys, key) = test_keys(&temp);
    let app = "in.example";
    let seen = test_owner(&core)
        .register(app, key.clone(), keys.second_public().unwrap())
        .unwrap()
        .seen;
    let _ = publish_build(&core, &keys, app, &key, seen);
    let mut settings = Settings::read(&home).unwrap();
    settings.store = store_path;
    settings.listen = "127.0.0.1:0".parse().unwrap();
    let setup = Setup::with_core(settings, core.clone()).unwrap();
    let running = setup
        .build(&[&logins, &counts, &stop_bad])
        .unwrap()
        .start("127.0.0.1:0")
        .unwrap();
    let address = running.address;
    let state_only =
        crate::logins::make_login(&home, "reader", &["--app", app, "--may", "state"]).unwrap();
    let ops = crate::logins::make_login(
        &home,
        "ops",
        &["--app", app, "--channel", "main", "--may", "state,stop"],
    )
    .unwrap();
    let boss = crate::logins::make_login(
        &home,
        "boss",
        &[
            "--app",
            app,
            "--channel",
            "main",
            "--may",
            "state,stop,revert",
        ],
    )
    .unwrap();
    let other_channel = crate::logins::make_login(
        &home,
        "beta",
        &[
            "--app",
            app,
            "--channel",
            "beta",
            "--may",
            "state,stop,revert",
        ],
    )
    .unwrap();
    let other_app = crate::logins::make_login(
        &home,
        "other",
        &["--app", "in.other", "--may", "state,stop,revert"],
    )
    .unwrap();
    let path = format!("/ext/stop_bad/{app}/main");
    let get = |token: &str| api(address, "GET", &path, token, "", "");
    let post =
        |token: &str, body: &str| api(address, "POST", &path, token, "application/json", body);
    assert!(get("").starts_with("HTTP/1.1 401 "));
    assert!(post("", "{}").starts_with("HTTP/1.1 401 "));
    assert!(get(&state_only).starts_with("HTTP/1.1 200 "));
    let denied = post(&state_only, r#"{"seen":0,"rule":"on","take_back":false}"#);
    assert!(denied.starts_with("HTTP/1.1 403 "), "{denied}");
    assert!(get(&other_channel).starts_with("HTTP/1.1 403 "));
    assert!(get(&other_app).starts_with("HTTP/1.1 403 "));
    assert!(
        post(
            &other_channel,
            r#"{"seen":0,"rule":"on","take_back":false}"#
        )
        .starts_with("HTTP/1.1 403 ")
    );
    let bad_body = post(&ops, "not json");
    assert!(bad_body.starts_with("HTTP/1.1 400 "), "{bad_body}");
    let extra = post(
        &ops,
        r#"{"seen":0,"rule":"on","take_back":false,"reason":"x","more":1}"#,
    );
    assert!(extra.starts_with("HTTP/1.1 400 "), "{extra}");
    let bad_rule = post(
        &ops,
        r#"{"seen":0,"rule":"2%","take_back":false,"reason":"x"}"#,
    );
    assert!(bad_rule.starts_with("HTTP/1.1 422 "), "{bad_rule}");
    let ok = post(
        &ops,
        r#"{"seen":0,"rule":"2% 2x from 200","take_back":false,"reason":"watch"}"#,
    );
    assert!(ok.starts_with("HTTP/1.1 200 "), "{ok}");
    let stale = post(
        &ops,
        r#"{"seen":0,"rule":"on","take_back":false,"reason":"again"}"#,
    );
    assert!(stale.starts_with("HTTP/1.1 409 "), "{stale}");
    let allowed = post(
        &boss,
        r#"{"seen":1,"rule":"5% 3x from 1000","take_back":true,"reason":"revert"}"#,
    );
    assert!(allowed.starts_with("HTTP/1.1 200 "), "{allowed}");
    let shown = get(&boss);
    assert!(shown.contains("\"seen\":2"), "{shown}");
    assert!(shown.contains("\"rule\":\"5% 3x from 1000\""), "{shown}");
    assert!(shown.contains("\"take_back\":true"), "{shown}");
    let values = setup.own("stop_bad").unwrap().values(app, "main").unwrap();
    let latest = values.latest().unwrap().unwrap();
    assert_eq!(latest.who, "boss");
    assert_eq!(latest.reason, "revert");
    running.stop();
}

#[test]
fn the_stopping_rule_reads_no_counts_while_off_and_once_for_an_app() {
    use drip_server_core::{Action, Command, Folder, Rollout};
    use std::sync::atomic::{AtomicU64, AtomicUsize};

    let temp = Temp::new("stop-bad-reads");
    let now = Arc::new(AtomicU64::new(NOW));
    let clock = now.clone();
    let core = Arc::new(
        Core::open_with_clock(
            Box::new(Folder::new(&temp.0.join("core-store")).unwrap()),
            move || clock.load(Ordering::SeqCst),
        )
        .unwrap(),
    );
    let (keys, key) = test_keys(&temp);
    let app = "in.example";
    let seen = test_owner(&core)
        .register(app, key.clone(), keys.second_public().unwrap())
        .unwrap()
        .seen;
    let (seen, build_slip) = publish_build(&core, &keys, app, &key, seen);
    let created = test_owner(&core)
        .change(app, seen, "beta", Command::Create, "test")
        .unwrap()
        .seen;
    let rollout = Rollout::decode("10").unwrap();
    let (seen, _) = publish_air(
        &core,
        &keys,
        app,
        &key,
        created,
        2,
        build_slip,
        None,
        drip_server_core::Delivery::With(rollout.clone()),
    );
    let _ = seen;
    test_owner(&core)
        .change(
            app,
            test_seen(&core, app),
            "beta",
            Command::Give {
                release: 2,
                rollout,
            },
            "test",
        )
        .unwrap();
    let ops = Arc::new(AtomicUsize::new(0));
    let counting = Arc::new(Counting {
        inner: Folder::new(&temp.0.join("counts-store")).unwrap(),
        ops: ops.clone(),
    });
    let counts = crate::counts::Counts::open(Own::new(counting, "counts").unwrap(), None).unwrap();
    let stop_own = Own::new(
        Arc::new(Folder::new(&temp.0.join("stop-store")).unwrap()),
        "stop_bad",
    )
    .unwrap();
    let caller = core
        .context(
            "the counts",
            &["*"],
            &["*"],
            &[Action::State, Action::Stop, Action::Revert],
        )
        .unwrap();
    ops.store(0, Ordering::SeqCst);
    crate::stop_bad::look(&caller, &stop_own, &counts, &Default::default());
    assert_eq!(
        ops.load(Ordering::SeqCst),
        0,
        "the counts were read while off"
    );
    stop_own
        .values(app, "main")
        .unwrap()
        .change(0, "ann", "test", "rule on\ntake_back false")
        .unwrap();
    ops.store(0, Ordering::SeqCst);
    crate::stop_bad::look(&caller, &stop_own, &counts, &Default::default());
    let one = ops.load(Ordering::SeqCst);
    assert!(one > 0, "the counts weren't read while on");
    stop_own
        .values(app, "beta")
        .unwrap()
        .change(0, "ann", "test", "rule on\ntake_back false")
        .unwrap();
    ops.store(0, Ordering::SeqCst);
    crate::stop_bad::look(&caller, &stop_own, &counts, &Default::default());
    assert_eq!(
        ops.load(Ordering::SeqCst),
        one,
        "two channels read the report more than once"
    );
}

#[test]
fn the_dashboard_logs_in_with_the_login_and_ends_its_session() {
    use drip_server_core::Folder;
    use std::sync::atomic::AtomicU64;

    let temp = Temp::new("dash-login");
    let home = temp.0.join("home");
    crate::new(&home).unwrap();
    let login = crate::logins::make_login(&home, "owner", &[]).unwrap();
    let secret = login.split_once(':').unwrap().1.to_string();
    let now = Arc::new(AtomicU64::new(NOW));
    let clock = now.clone();
    let store = temp.0.join("home/store");
    let core = Arc::new(
        Core::open_with_clock(Box::new(Folder::new(&store).unwrap()), move || {
            clock.load(Ordering::SeqCst)
        })
        .unwrap(),
    );
    let mut settings = Settings::read(&home).unwrap();
    settings.listen = "127.0.0.1:0".parse().unwrap();
    let setup = Setup::with_core(settings, core.clone()).unwrap();
    let running = setup
        .build(&[&logins, &dashboard])
        .unwrap()
        .start("127.0.0.1:0")
        .unwrap();
    let address = running.address;
    // `/` leads to the pages, also without a login.
    let above = dash_web(address, "GET /", "", "");
    assert_eq!(
        (above.status, above.header("Location")),
        (303, Some("/ext/dashboard"))
    );
    // No cookie means the login page, with no app data.
    for path in [
        "/ext/dashboard",
        "/ext/dashboard/in.example",
        "/ext/dashboard/x",
    ] {
        let got = dash_web(address, &format!("GET {path}"), "", "");
        assert!(is_login_page(&got), "{path}: {}", got.body);
        got.lacks("There is");
        assert_eq!(
            got.header("Content-Security-Policy"),
            Some(
                "default-src 'none'; style-src 'self'; form-action 'self'; frame-ancestors 'none'; base-uri 'none'"
            )
        );
        assert_eq!(got.header("Cache-Control"), Some("no-store"));
        assert_eq!(got.header("X-Frame-Options"), Some("DENY"));
        assert_eq!(got.header("Content-Type"), Some("text/html; charset=utf-8"));
    }
    // A link from another site comes without the cookie and says to go on.
    let link = dash_web(
        address,
        "GET /ext/dashboard/in.example",
        "Sec-Fetch-Site: cross-site\r\n",
        "",
    );
    assert!(is_login_page(&link));
    link.has("<a href=\"/ext/dashboard/in.example\">go on</a>");
    // Every wrong login hears the same, with no cookie.
    let wrong = dash_web(
        address,
        "POST /ext/dashboard/login",
        DASH_OWN,
        &dash_form(&[("to", ""), ("login", "owner:0")]),
    );
    assert!(is_login_page(&wrong) && wrong.header("Set-Cookie").is_none());
    wrong.has("This login isn&#39;t right");
    for login in [format!("nobody:{secret}"), secret.clone(), String::new()] {
        let got = dash_web(
            address,
            "POST /ext/dashboard/login",
            DASH_OWN,
            &dash_form(&[("to", ""), ("login", &login)]),
        );
        assert_eq!(
            (got.status, got.head.as_str(), got.body.as_str()),
            (wrong.status, wrong.head.as_str(), wrong.body.as_str())
        );
    }
    // A right login gets the session cookie.
    let got = dash_web(
        address,
        "POST /ext/dashboard/login",
        DASH_OWN,
        &dash_form(&[("to", ""), ("login", &format!("{login}\n"))]),
    );
    assert_eq!(
        (got.status, got.header("Location")),
        (303, Some("/ext/dashboard"))
    );
    let set = got.header("Set-Cookie").unwrap();
    let (first, rest) = set.split_once("; ").unwrap();
    assert_eq!(
        rest,
        "Path=/; HttpOnly; SameSite=Strict; Max-Age=604800; Secure"
    );
    let value = first.strip_prefix("__Host-drip=").unwrap();
    assert_eq!(value.len(), 64);
    assert_ne!(value, secret);
    let cookie = got.cookie();
    let page = dash_web(address, "GET /ext/dashboard", &cookie, "");
    assert_eq!(page.status, 200, "{}", page.body);
    page.has("<h1>All apps</h1>");
    page.has("No app is here yet");
    // The store holds only the hash of the session secret, not the secret or the login secret.
    let folder = store.join("own/dashboard/sessions");
    let entries: Vec<_> = std::fs::read_dir(&folder).unwrap().collect();
    assert_eq!(entries.len(), 1);
    let entry = entries[0].as_ref().unwrap();
    let name = entry.file_name().to_string_lossy().into_owned();
    let text = std::fs::read_to_string(entry.path()).unwrap();
    assert_ne!(name, value);
    assert!(!text.contains(&secret) && !text.contains(value));
    // Another site and a bad token can't change or end anything.
    let token = page.field("token");
    let foreign = dash_web(
        address,
        "POST /ext/dashboard/logout",
        &format!("Sec-Fetch-Site: cross-site\r\n{cookie}"),
        &dash_form(&[("token", &token)]),
    );
    assert_eq!(foreign.status, 403);
    for bad in ["", &token[..63], &"0".repeat(64)] {
        let got = dash_web(
            address,
            "POST /ext/dashboard/logout",
            &format!("{DASH_OWN}{cookie}"),
            &dash_form(&[("token", bad)]),
        );
        assert_eq!(got.status, 403);
    }
    // The logout button ends this session.
    let out = dash_web(
        address,
        "POST /ext/dashboard/logout",
        &format!("{DASH_OWN}{cookie}"),
        &dash_form(&[("token", &token)]),
    );
    assert_eq!(out.status, 303);
    assert!(out.header("Set-Cookie").unwrap().contains("Max-Age=0"));
    assert!(is_login_page(&dash_web(
        address,
        "GET /ext/dashboard",
        &cookie,
        ""
    )));
    // A session ends when the login is removed or changed.
    let inside = |offset: u64| {
        let text = crate::logins::make_login(&home, &format!("user{offset}"), &[]).unwrap();
        let got = dash_web(
            address,
            "POST /ext/dashboard/login",
            DASH_OWN,
            &dash_form(&[("to", ""), ("login", &text)]),
        );
        (text, got.cookie())
    };
    let (token2, cookie2) = inside(1);
    crate::Logins::open(&home).unwrap().remove("user1").unwrap();
    assert!(is_login_page(&dash_web(
        address,
        "GET /ext/dashboard",
        &cookie2,
        ""
    )));
    let _ = token2;
    // A login page without HTTPS is refused, and its cookie is Secure no matter what a header says.
    for origin in [
        "http://releases.example.com",
        "http://localhost.example.com",
        "http://127.0.0.1.example.com",
        "http://localhost:80/path",
        "http://localhost:abc",
    ] {
        let plain = dash_web(
            address,
            "POST /ext/dashboard/login",
            &format!("Origin: {origin}\r\n"),
            &dash_form(&[("to", ""), ("login", &login)]),
        );
        assert_eq!(
            (plain.status, plain.header("Set-Cookie")),
            (403, None),
            "{origin}"
        );
        plain.has("This page came without HTTPS");
    }
    // Plain HTTP to this computer is allowed for trying it locally, with any port.
    for origin in [
        "http://localhost",
        "http://localhost:8087",
        "http://127.0.0.1",
        "http://127.0.0.1:8087",
        "http://[::1]",
        "http://[::1]:8087",
    ] {
        let local = dash_web(
            address,
            "POST /ext/dashboard/login",
            &format!("Origin: {origin}\r\n"),
            &dash_form(&[("to", ""), ("login", &login)]),
        );
        assert_eq!(local.status, 303, "{origin}: {}", local.body);
        assert!(local.header("Set-Cookie").is_some(), "{origin}");
    }
    let post = dash_web(
        address,
        "POST /ext/dashboard/logout",
        &format!("{DASH_OWN}{cookie}"),
        &dash_form(&[("token", &"0".repeat(64))]),
    );
    assert_eq!(post.status, 403);
    // The stylesheet is public, has no script or outside files, and no form can be huge.
    let style = dash_web(address, "GET /ext/dashboard/style", "", "");
    assert_eq!(style.status, 200);
    assert_eq!(
        style.header("Content-Type"),
        Some("text/css; charset=utf-8")
    );
    assert!(!style.body.contains("url(") && !style.body.contains("@import"));
    let fresh = dash_web(
        address,
        "POST /ext/dashboard/login",
        DASH_OWN,
        &dash_form(&[("to", ""), ("login", &login)]),
    )
    .cookie();
    let huge = dash_web(
        address,
        "POST /ext/dashboard/logout",
        &format!("{DASH_OWN}{fresh}"),
        &"a".repeat(9000),
    );
    assert_eq!(huge.status, 413);
    running.stop();
}

struct DashServer {
    _temp: Temp,
    home: PathBuf,
    core: Arc<Core>,
    address: std::net::SocketAddr,
    _running: drip_server_core::Running,
    token: String,
    keys: drip_release::Keys,
    key: drip_server_core::Key,
    seen: u64,
    slip: drip_engine::release::Name,
}

impl DashServer {
    fn new(name: &str) -> Self {
        Self::new_in(name, false)
    }

    fn new_in(name: &str, dashboard_first: bool) -> Self {
        use std::sync::atomic::AtomicU64;
        let temp = Temp::new(name);
        let home = temp.0.join("home");
        crate::new(&home).unwrap();
        let token = crate::logins::make_login(&home, "owner", &[]).unwrap();
        let clock = Arc::new(AtomicU64::new(NOW));
        let now = clock.clone();
        let core = Arc::new(
            Core::open_with_clock(
                Box::new(Folder::new(&temp.0.join("home/store")).unwrap()),
                move || now.load(Ordering::SeqCst),
            )
            .unwrap(),
        );
        let (keys, key) = test_keys(&temp);
        let app = "in.example";
        let seen = test_owner(&core)
            .register(app, key.clone(), keys.second_public().unwrap())
            .unwrap()
            .seen;
        let (seen, slip) = publish_build(&core, &keys, app, &key, seen);
        let mut settings = Settings::read(&home).unwrap();
        settings.listen = "127.0.0.1:0".parse().unwrap();
        let setup = Setup::with_core(settings, core.clone()).unwrap();
        let parts: Vec<Part<'_>> = if dashboard_first {
            vec![
                &dashboard, &counts, &stop_bad, &switches, &logins, &previews, &plans,
            ]
        } else {
            vec![
                &logins, &previews, &plans, &counts, &stop_bad, &switches, &dashboard,
            ]
        };
        let running = setup.build(&parts).unwrap().start("127.0.0.1:0").unwrap();
        Self {
            _temp: temp,
            home,
            core,
            address: running.address,
            _running: running,
            token,
            keys,
            key,
            seen,
            slip,
        }
    }

    fn publish(&mut self, number: u64) {
        let app = "in.example";
        let (seen, slip) = publish_air(
            &self.core,
            &self.keys,
            app,
            &self.key,
            test_seen(&self.core, app),
            number,
            self.slip,
            None,
            drip_server_core::Delivery::Default,
        );
        self.seen = seen;
        self.slip = slip;
    }

    fn publish_switch(&mut self, number: u64, mut exports: Vec<drip_code::exports::Export>) {
        use drip_engine::release::sha256;
        use drip_release::{Listed, Slip, Went};
        use drip_server_core::Part;
        let app = "in.example";
        exports.sort_by(|a, b| (&a.plugin, &a.name).cmp(&(&b.plugin, &b.name)));
        let module = test_module(number);
        let mut list = test_list(app, &self.key, number, &module, None);
        list.exports = exports;
        list.made_for = list.short_name();
        let list_bytes = list.encode().unwrap();
        let list_name = sha256(&list_bytes);
        let signed_list = self.keys.signed(None, &list_bytes).unwrap();
        let signed_name = sha256(&signed_list);
        let slip = Slip {
            app: app.into(),
            number,
            version: format!("1.{}", number - 1),
            at: 1_800_000_000,
            by: "Ann".into(),
            after: Some(self.slip),
            lists: vec![Listed {
                list: list_name,
                went: Went::Air(signed_name),
            }],
            ..Slip::default()
        };
        let signed = self.keys.signed(None, slip.encode().as_bytes()).unwrap();
        let owner = test_owner(&self.core);
        owner
            .put(app, Part::File(sha256(&module)), &module)
            .unwrap();
        owner
            .put(app, Part::Paper(signed_name), &signed_list)
            .unwrap();
        let done = owner
            .release(
                app,
                test_seen(&self.core, app),
                &signed,
                drip_server_core::Delivery::Default,
            )
            .unwrap();
        self.seen = done.seen;
        self.slip = sha256(&signed);
    }

    fn publish_preview(&mut self, number: u64, slug: &str, ttl: u64) {
        let app = "in.example";
        let (seen, slip) = publish_air(
            &self.core,
            &self.keys,
            app,
            &self.key,
            test_seen(&self.core, app),
            number,
            self.slip,
            Some(slug),
            drip_server_core::Delivery::Preview(ttl),
        );
        self.seen = seen;
        self.slip = slip;
    }

    fn login(&self) -> String {
        let got = dash_web(
            self.address,
            "POST /ext/dashboard/login",
            DASH_OWN,
            &dash_form(&[("to", ""), ("login", &self.token)]),
        );
        assert_eq!(got.status, 303, "{}", got.body);
        got.cookie()
    }

    fn get(&self, path: &str, cookie: &str) -> DashGot {
        dash_web(
            self.address,
            &format!("GET /ext/dashboard{path}"),
            cookie,
            "",
        )
    }

    fn post(&self, path: &str, cookie: &str, fields: &[(&str, &str)]) -> DashGot {
        let headers = format!("{DASH_OWN}{cookie}");
        dash_web(
            self.address,
            &format!("POST /ext/dashboard{path}"),
            &headers,
            &dash_form(fields),
        )
    }

    fn ask(&self, cookie: &str, page: &DashGot, fields: &[(&str, &str)]) -> DashGot {
        let (token, seen) = (page.field("token"), page.field("seen"));
        let switch_seen = page.maybe_field("switch_seen");
        let mut all: Vec<(&str, &str)> = vec![("token", &token), ("seen", &seen)];
        if let Some(switch_seen) = &switch_seen {
            all.push(("switch_seen", switch_seen));
        }
        all.extend_from_slice(fields);
        self.post("/in.example/ask", cookie, &all)
    }

    fn yes(&self, cookie: &str, page: &DashGot) -> DashGot {
        let token = page.field("token");
        let seen = page.field("seen");
        let names = [
            "what",
            "channel",
            "release",
            "share",
            "rule",
            "steps",
            "at",
            "ttl",
            "take_back",
            "reason",
            "rule_seen",
            "switch",
            "switch_seen",
            "value",
        ];
        let stored: Vec<(&str, String)> = names
            .iter()
            .filter_map(|name| Some((*name, page.maybe_field(name)?)))
            .collect();
        let mut fields: Vec<(&str, &str)> = vec![("token", &token), ("seen", &seen)];
        for (name, value) in &stored {
            fields.push((name, value));
        }
        self.post("/in.example/do", cookie, &fields)
    }

    fn does(&self, cookie: &str, fields: &[(&str, &str)]) -> DashGot {
        let ask = self.ask(cookie, &self.get("/in.example", cookie), fields);
        assert_eq!(ask.status, 200, "{}", ask.body);
        let done = self.yes(cookie, &ask);
        assert_eq!(done.status, 200, "{}", done.body);
        assert!(done.body.contains("<h1>Done</h1>"), "{}", done.body);
        done
    }
}

#[test]
fn the_dashboard_shows_parts_installed_after_it() {
    let real = DashServer::new_in("dash-order", true);
    let app = "in.example";
    let cookie = real.login();
    let page = real.get(&format!("/{app}"), &cookie);
    assert_eq!(page.status, 200, "{}", page.body);
    page.has("Counts and memory");
    page.has("Switches");
    page.has("Stop a bad release by itself");
    let counts = real.get(&format!("/{app}/counts"), &cookie);
    assert_eq!(counts.status, 200, "{}", counts.body);
    counts.has("<h1>Counts for <a href=\"/ext/dashboard/in.example\">in.example</a></h1>");
    let switches = real.get(&format!("/{app}/switches"), &cookie);
    assert_eq!(switches.status, 200, "{}", switches.body);
    switches.has("No release declares a switch.");
}

#[test]
fn the_dashboard_pages_show_channels_releases_and_previews_and_their_buttons_change_them() {
    use drip_server_core::Query;
    let mut real = DashServer::new("dash-pages");
    let app = "in.example";
    let cookie = real.login();
    // An app with its first release.
    let page = real.get(&format!("/{app}"), &cookie);
    assert_eq!(page.status, 200, "{}", page.body);
    page.has("<h1>in.example</h1>");
    page.has("It has release 1, version 1.0 for all phones");
    // Create a new channel.
    let ask = real.ask(
        &cookie,
        &page,
        &[("what", "channel"), ("channel", " beta ")],
    );
    assert_eq!(ask.status, 200, "{}", ask.body);
    ask.has("<code>beta</code> is a new channel");
    ask.has("No phone gets anything else");
    let done = real.yes(&cookie, &ask);
    assert_eq!(done.status, 200, "{}", done.body);
    done.has("<bdi>owner</bdi> made the channel <code>beta</code>");
    // Where new releases go.
    let done = real.does(
        &cookie,
        &[("what", "new"), ("channel", "beta"), ("share", "25")],
    );
    done.has("<bdi>owner</bdi> let new releases go to 25% of the phones of <code>beta</code>");
    let page = real.get(&format!("/{app}"), &cookie);
    page.has("New releases go to 25% of the phones of <code>beta</code>");
    // A second release goes to beta as the new default says.
    real.publish(2);
    let page = real.get(&format!("/{app}"), &cookie);
    page.has("<option value=\"2\">release 2, version 1.1</option>");
    // Give release 2 to main with a plan.
    let ask = real.ask(
        &cookie,
        &page,
        &[
            ("what", "give"),
            ("channel", "main"),
            ("release", "2"),
            ("share", "10, 40 after 6h, 100 after 1d"),
        ],
    );
    assert_eq!(ask.status, 200, "{}", ask.body);
    ask.has("Of 100 phones of <code>main</code>, about 10 get release 2, version 1.1, and the others get release 1, version 1.0");
    let done = real.yes(&cookie, &ask);
    assert_eq!(done.status, 200, "{}", done.body);
    done.has("gave release 2, version 1.1");
    let page = real.get(&format!("/{app}"), &cookie);
    page.has("Go on to 40% now");
    // Next step now.
    let done = real.does(&cookie, &[("what", "next"), ("channel", "main")]);
    done.has("let release 2, version 1.1 go to 40%");
    // Change the share down to 20.
    let ask = real.ask(
        &cookie,
        &real.get(&format!("/{app}"), &cookie),
        &[("what", "share"), ("channel", "main"), ("share", "20")],
    );
    assert_eq!(ask.status, 200, "{}", ask.body);
    ask.has("about 20 get release 2, version 1.1");
    ask.has("About 40 of 100 may have release 2 already, and keep it");
    let done = real.yes(&cookie, &ask);
    assert_eq!(done.status, 200, "{}", done.body);
    // Stop it.
    let ask = real.ask(
        &cookie,
        &real.get(&format!("/{app}"), &cookie),
        &[("what", "stop"), ("channel", "main")],
    );
    assert_eq!(ask.status, 200, "{}", ask.body);
    ask.has("all 100 get release 1, version 1.0");
    ask.has("About 20 of 100 may have release 2 already, and keep it");
    ask.has("<code>drip rollback .. --send</code> repairs those");
    let done = real.yes(&cookie, &ask);
    assert_eq!(done.status, 200, "{}", done.body);
    done.has("<bdi>owner</bdi> stopped release 2, version 1.1 in <code>main</code>");
    let page = real.get(&format!("/{app}"), &cookie);
    page.has("Stopped: release 2");
    page.has("Go on with release 2");
    // It goes on again with 50%, then to all phones.
    let ask = real.ask(
        &cookie,
        &page,
        &[
            ("what", "give"),
            ("channel", "main"),
            ("release", "2"),
            ("share", "50"),
        ],
    );
    assert_eq!(ask.status, 200, "{}", ask.body);
    ask.has("Release 2 was stopped here before");
    ask.has("about 50 get release 2, version 1.1");
    let done = real.yes(&cookie, &ask);
    assert_eq!(done.status, 200, "{}", done.body);
    let page = real.get(&format!("/{app}"), &cookie);
    page.has("Give it to all phones");
    let done = real.does(
        &cookie,
        &[
            ("what", "share"),
            ("channel", "main"),
            ("share", "100"),
            ("rule", ""),
            ("steps", ""),
        ],
    );
    done.has("let release 2, version 1.1 go to all phones of <code>main</code>");
    let (_, _, state) = match test_owner(&real.core).state(Query::App(app)).unwrap() {
        drip_server_core::View::App {
            seen, now, state, ..
        } => (seen, now, *state),
        _ => unreachable!(),
    };
    assert_eq!(state.channels["main"].at(), 2);
    assert!(state.channels["main"].going.is_none());
    // A preview is shown apart and can be extended and ended.
    real.publish_preview(3, "login-fix", 7 * 86_400);
    let page = real.get(&format!("/{app}"), &cookie);
    assert_eq!(page.status, 200, "{}", page.body);
    let channels_at = page.body.find("<h2>Channels</h2>").unwrap();
    let previews_at = page.body.find("<h2>Previews</h2>").unwrap();
    let releases_at = page.body.find("<h2>Releases</h2>").unwrap();
    assert!(channels_at < previews_at && previews_at < releases_at);
    let between = &page.body[channels_at..previews_at];
    let previews = &page.body[previews_at..releases_at];
    assert!(!between.contains("preview/login-fix"), "{between}");
    assert!(previews.contains("preview/login-fix"), "{previews}");
    assert!(previews.contains("Ends "), "{previews}");
    assert!(previews.contains("End now"), "{previews}");
    assert!(previews.contains("Give it more time"), "{previews}");
    assert!(
        previews.contains("/ext/preview/in.example/login-fix"),
        "{previews}"
    );
    let ask = real.ask(
        &cookie,
        &page,
        &[
            ("what", "preview"),
            ("channel", "preview/login-fix"),
            ("ttl", "30d"),
        ],
    );
    assert_eq!(ask.status, 200, "{}", ask.body);
    let done = real.yes(&cookie, &ask);
    assert_eq!(done.status, 200, "{}", done.body);
    done.has("extended preview");
    let ask = real.ask(
        &cookie,
        &real.get(&format!("/{app}"), &cookie),
        &[("what", "expire"), ("channel", "preview/login-fix")],
    );
    assert_eq!(ask.status, 200, "{}", ask.body);
    let done = real.yes(&cookie, &ask);
    assert_eq!(done.status, 200, "{}", done.body);
    done.has("ended preview");
    // What can't be done says why and changes nothing.
    let page = real.get(&format!("/{app}"), &cookie);
    let before = test_seen(&real.core, app);
    for (fields, status, why) in [
        (
            vec![
                ("what", "give"),
                ("channel", "main"),
                ("release", "1"),
                ("share", "100"),
            ],
            422,
            "they take no older one",
        ),
        (
            vec![("what", "share"), ("channel", "main"), ("share", "20")],
            422,
            "nothing to share out",
        ),
        (
            vec![
                ("what", "share"),
                ("channel", "beta"),
                ("share", "50, 20 after 1h"),
            ],
            422,
            "higher than the one before",
        ),
        (
            vec![("what", "share"), ("channel", "beta"), ("share", "<b>")],
            422,
            "<code>&lt;b&gt;</code> isn&#39;t a share",
        ),
        (
            vec![("what", "next"), ("channel", "beta")],
            422,
            "has no plan",
        ),
        (
            vec![("what", "stop"), ("channel", "../x")],
            422,
            "There is no channel",
        ),
        (
            vec![("what", "channel"), ("channel", "<b>")],
            422,
            "can&#39;t be a channel",
        ),
        (
            vec![("what", "channel"), ("channel", "a\nstop main")],
            422,
            "can&#39;t be a channel",
        ),
        (
            vec![("what", "release"), ("channel", "main")],
            400,
            "isn&#39;t a request",
        ),
        (vec![("what", "stop")], 400, "isn&#39;t a request"),
    ] {
        let got = real.ask(&cookie, &page, &fields);
        assert_eq!(got.status, status, "{}", got.body);
        got.has(why);
        got.lacks("<script");
    }
    assert_eq!(test_seen(&real.core, app), before);
    // Only the token holder can act; foreign pages and bad tokens can't.
    let (token, seen) = (page.field("token"), page.field("seen"));
    assert_eq!(
        real.post(
            "/in.example/do",
            &cookie,
            &[("seen", &seen), ("what", "stop"), ("channel", "main")]
        )
        .status,
        403
    );
    let foreign = dash_web(
        real.address,
        "POST /ext/dashboard/in.example/ask",
        &format!("Sec-Fetch-Site: cross-site\r\n{cookie}"),
        &dash_form(&[("token", &token), ("seen", &seen), ("what", "stop")]),
    );
    assert_eq!(foreign.status, 403);
    for bad in [
        vec![],
        vec![("what", "step"), ("channel", "main")],
        vec![
            ("what", "give"),
            ("channel", "main"),
            ("release", "00"),
            ("share", "100"),
        ],
        vec![
            ("what", "give"),
            ("channel", "main"),
            ("release", "x"),
            ("share", "100"),
        ],
    ] {
        let mut fields = vec![("token", token.as_str()), ("seen", seen.as_str())];
        fields.extend(bad);
        let got = real.post("/in.example/do", &cookie, &fields);
        assert!(
            got.status == 400 || got.status == 422,
            "{fields:?}: {}",
            got.status
        );
    }
    // Every page keeps the same safety headers and escapes text.
    for got in [
        real.get("", &cookie),
        real.get(&format!("/{app}"), &cookie),
        real.get("/in.other", &cookie),
        real.get("/x", &cookie),
    ] {
        assert!(matches!(got.status, 200 | 404));
        assert_eq!(
            got.header("Content-Security-Policy"),
            Some(
                "default-src 'none'; style-src 'self'; form-action 'self'; frame-ancestors 'none'; base-uri 'none'"
            )
        );
        assert_eq!(got.header("Cache-Control"), Some("no-store"));
        assert_eq!(got.header("X-Frame-Options"), Some("DENY"));
        got.lacks("<script");
        for no in [" style=", " src=", "href=\"http", "url("] {
            got.lacks(no);
        }
    }
}

#[test]
fn the_dashboard_shows_changes_newest_first_fifty_at_a_time_and_counts_a_double_yes_once() {
    let mut real = DashServer::new("dash-changes");
    let app = "in.example";
    let cookie = real.login();
    let page = real.get(&format!("/{app}"), &cookie);
    page.has("<h2>Changes</h2>");
    // Make 52 channels to go past one page of 50 changes.
    for at in 0..52 {
        test_owner(&real.core)
            .change(
                app,
                test_seen(&real.core, app),
                &format!("c{at}"),
                drip_server_core::Command::Create,
                "for the list",
            )
            .unwrap();
    }
    let page = real.get(&format!("/{app}/changes"), &cookie);
    assert_eq!(page.status, 200, "{}", page.body);
    assert_eq!(page.body.matches("<li>").count(), 50, "{}", page.body);
    page.has("Older ones");
    page.has("for the list");
    page.has("made the channel <code>c51</code>");
    let marker = "href=\"/ext/dashboard/in.example/changes/";
    let at = page.body.find(marker).unwrap() + "href=\"".len();
    let link = &page.body[at..at + page.body[at..].find('"').unwrap()];
    let older = real.get(link.strip_prefix("/ext/dashboard").unwrap(), &cookie);
    assert_eq!(older.status, 200, "{}", older.body);
    assert!(older.body.matches("<li>").count() < 50, "{}", older.body);
    older.has("added the app");
    older.lacks("Older ones");
    // Pressing Yes twice by the same person counts once and still says Done.
    real.publish(2);
    let page = real.get(&format!("/{app}"), &cookie);
    let ask = real.ask(&cookie, &page, &[("what", "stop"), ("channel", "main")]);
    assert_eq!(ask.status, 200, "{}", ask.body);
    let done = real.yes(&cookie, &ask);
    assert_eq!(done.status, 200, "{}", done.body);
    let count = test_seen(&real.core, app);
    let again = real.yes(&cookie, &ask);
    assert_eq!(again.status, 200, "{}", again.body);
    again.has("<h1>Done</h1>");
    again.has("stopped release 2, version 1.1 in <code>main</code>");
    assert_eq!(test_seen(&real.core, app), count);

    // Another person who saw the old page hears that the app changed.
    let mut other = DashServer::new("dash-changes-two");
    other.publish(2);
    let owner_cookie = other.login();
    let login = crate::logins::make_login(&other.home, "ben", &[]).unwrap();
    let ben_cookie = dash_web(
        other.address,
        "POST /ext/dashboard/login",
        DASH_OWN,
        &dash_form(&[("to", ""), ("login", &login)]),
    )
    .cookie();
    let stop = [("what", "stop"), ("channel", "main")];
    let owner_page = other.get(&format!("/{app}"), &owner_cookie);
    let ben_page = other.get(&format!("/{app}"), &ben_cookie);
    let ben_ask = other.ask(&ben_cookie, &ben_page, &stop);
    let owner_ask = other.ask(&owner_cookie, &owner_page, &stop);
    let done = other.yes(&owner_cookie, &owner_ask);
    assert_eq!(done.status, 200, "{}", done.body);
    let late = other.yes(&ben_cookie, &ben_ask);
    assert_eq!(late.status, 409, "{}", late.body);
    late.has("The app has changed. Look again");
    let stale = other.ask(&ben_cookie, &ben_page, &stop);
    assert_eq!(stale.status, 409, "{}", stale.body);
}

#[test]
fn the_dashboard_shows_counts_and_the_stopping_rule_and_their_buttons_keep_their_rights() {
    let real = DashServer::new("dash-counts");
    let app = "in.example";
    let cookie = real.login();
    // Counts from the same report as the endpoint, with bug places and sources.
    let body = counts_body(app, "2027-01-15", 1, "shop-42", "own");
    let answer = api(
        real.address,
        "POST",
        &format!("/ext/counts/{app}"),
        "",
        "text/plain",
        &body,
    );
    assert!(answer.starts_with("HTTP/1.1 200 "), "{answer}");
    let page = real.get(&format!("/{app}"), &cookie);
    page.has("/ext/dashboard/in.example/counts");
    let counts = real.get(&format!("/{app}/counts"), &cookie);
    assert_eq!(counts.status, 200, "{}", counts.body);
    for fragment in [
        "<table",
        "<svg",
        "drip bug",
        "Range 3:7 0:2",
        "2 starts",
        "1 bad",
        "Id sources",
        "0 keystore, 0 random, 1 own",
        "1 phones",
    ] {
        counts.has(fragment);
    }
    counts.lacks("<script");
    // The stopping rule is off at first and shows who changed it last.
    let page = real.get(&format!("/{app}"), &cookie);
    page.has("Stop a bad release by itself");
    page.has("Now no release of <code>main</code> stops by itself");
    let old_page = real.get(&format!("/{app}"), &cookie);
    let ask = real.ask(
        &cookie,
        &page,
        &[
            ("what", "rule"),
            ("channel", "main"),
            ("rule_seen", "0"),
            ("rule", "on"),
            ("take_back", "no"),
            ("reason", "watch it"),
        ],
    );
    assert_eq!(ask.status, 200, "{}", ask.body);
    ask.has("Now no release of <code>main</code> stops by itself");
    ask.has("After this a release of <code>main</code> stops by itself when 2 of 100 starts are bad, and 2 times as many as with the release before, from 200 starts on");
    let done = real.yes(&cookie, &ask);
    assert_eq!(done.status, 200, "{}", done.body);
    done.has("changed the stopping rule of <code>main</code>");
    let page = real.get(&format!("/{app}"), &cookie);
    page.has("Now a release of <code>main</code> stops by itself when 2 of 100 starts are bad");
    page.has("Last changed by <bdi>owner</bdi>");
    page.has("watch it");
    // Pressing Yes twice is the same change once.
    let again = real.yes(&cookie, &ask);
    assert_eq!(again.status, 200, "{}", again.body);
    again.has("<h1>Done</h1>");
    // A stale rule page is refused.
    let stale = real.ask(
        &cookie,
        &old_page,
        &[
            ("what", "rule"),
            ("channel", "main"),
            ("rule_seen", "0"),
            ("rule", "off"),
            ("take_back", "no"),
            ("reason", "later"),
        ],
    );
    assert_eq!(stale.status, 409, "{}", stale.body);
    stale.has("The stopping rule has changed. Look again");
    // A login without Stop or Revert can read the rule and sees no buttons for what it may not do.
    let ops =
        crate::logins::make_login(&real.home, "ops", &["--app", app, "--may", "state"]).unwrap();
    let ops_cookie = dash_web(
        real.address,
        "POST /ext/dashboard/login",
        DASH_OWN,
        &dash_form(&[("to", ""), ("login", &ops)]),
    )
    .cookie();
    let ops_page = real.get(&format!("/{app}"), &ops_cookie);
    assert_eq!(ops_page.status, 200, "{}", ops_page.body);
    ops_page.has("Now a release of <code>main</code> stops by itself");
    ops_page.lacks("name=\"rule_seen\"");
    ops_page.lacks("Stop release");
    ops_page.lacks("Give it to all phones");
    ops_page.lacks("Bring back phones");
    let ops_token = ops_page.field("token");
    let seen = test_seen(&real.core, app).to_string();
    let denied = real.post(
        "/in.example/ask",
        &ops_cookie,
        &[
            ("token", &ops_token),
            ("seen", &seen),
            ("what", "stop"),
            ("channel", "main"),
        ],
    );
    assert_eq!(denied.status, 403, "{}", denied.body);
}

#[test]
fn without_the_counts_or_stop_bad_parts_their_pages_and_links_are_gone() {
    let temp = Temp::new("dash-without");
    let home = temp.0.join("home");
    crate::new(&home).unwrap();
    let token = crate::logins::make_login(&home, "owner", &[]).unwrap();
    let core = Arc::new(
        Core::open_with_clock(
            Box::new(Folder::new(&temp.0.join("store")).unwrap()),
            || NOW,
        )
        .unwrap(),
    );
    let (keys, key) = test_keys(&temp);
    let second = keys.second_public().unwrap();
    let seen = test_owner(&core)
        .register("in.example", key.clone(), second)
        .unwrap()
        .seen;
    let (app_seen, _) = publish_build(&core, &keys, "in.example", &key, seen);
    let mut settings = Settings::read(&home).unwrap();
    settings.listen = "127.0.0.1:0".parse().unwrap();
    let setup = Setup::with_core(settings, core).unwrap();
    let running = setup
        .build(&[&logins, &dashboard])
        .unwrap()
        .start("127.0.0.1:0")
        .unwrap();
    let address = running.address;
    let cookie = dash_web(
        address,
        "POST /ext/dashboard/login",
        DASH_OWN,
        &dash_form(&[("to", ""), ("login", &token)]),
    )
    .cookie();
    let page = dash_web(address, "GET /ext/dashboard/in.example", &cookie, "");
    assert_eq!(page.status, 200, "{}", page.body);
    page.lacks("Counts and memory");
    page.lacks("Switches");
    page.lacks("Stop a bad release by itself");
    for path in ["/counts", "/switches"] {
        let got = dash_web(
            address,
            &format!("GET /ext/dashboard/in.example{path}"),
            &cookie,
            "",
        );
        assert_eq!(got.status, 404, "{}: {}", path, got.body);
    }
    let token_field = page.field("token");
    let seen_field = app_seen.to_string();
    let rule = dash_web(
        address,
        "POST /ext/dashboard/in.example/do",
        &format!("{DASH_OWN}{cookie}"),
        &dash_form(&[
            ("token", &token_field),
            ("seen", &seen_field),
            ("what", "rule"),
            ("channel", "main"),
            ("rule_seen", "0"),
            ("rule", "on"),
            ("take_back", "no"),
            ("reason", "sneak"),
        ]),
    );
    assert_eq!(rule.status, 404, "{}", rule.body);
}

#[test]
fn the_dashboard_shows_switches_confirms_edits_and_hides_buttons_without_rights() {
    use drip_code::exports::{Constant, Export};
    let mut real = DashServer::new("dash-switches");
    let app = "in.example";
    real.publish_switch(
        2,
        vec![Export {
            plugin: "switches".into(),
            name: "heading".into(),
            maker: "live".into(),
            value: Constant::Text("<script>default</script>".into()),
        }],
    );
    let cookie = real.login();
    let app_page = real.get(&format!("/{app}"), &cookie);
    app_page.has("/ext/dashboard/in.example/switches");
    let start = real.get(&format!("/{app}/switches"), &cookie);
    assert_eq!(start.status, 200, "{}", start.body);
    start.has("All channels share these settings");
    start.has("&lt;script&gt;default");
    start.lacks("<script>");
    let fields = [
        ("what", "switch-set"),
        ("switch", "heading"),
        ("value", "  <script>hello</script>  "),
        ("share", "10, 50 after 1h"),
        ("rule", "android 12.."),
        ("steps", "mon-fri 9-17 UTC"),
    ];
    let ask = real.ask(&cookie, &start, &fields);
    assert_eq!(ask.status, 200, "{}", ask.body);
    ask.has("After this");
    ask.has("about 10 of 100");
    ask.has("Yes, do it");
    ask.lacks("<script>");
    ask.has("  &lt;script&gt;hello&lt;/script&gt;  ");
    let mut quoted = fields;
    quoted[2] = ("value", "keep `this` verbatim");
    let quoted_ask = real.ask(&cookie, &start, &quoted);
    assert_eq!(quoted_ask.status, 200, "{}", quoted_ask.body);
    quoted_ask.has("keep `this` verbatim");
    let mut bad = fields;
    bad[1] = ("switch", "<script>bad</script>");
    bad[2] = ("value", "bad");
    let refused = real.ask(&cookie, &start, &bad);
    assert_eq!(refused.status, 422, "{}", refused.body);
    refused.lacks("<script>");
    let forged = real.post("/in.example/ask", &cookie, &fields);
    assert_eq!(forged.status, 403, "{}", forged.body);
    let home = real.home.clone();
    let core = real.core.clone();
    let setup = move || Setup::with_core(Settings::read(&home).unwrap(), core.clone()).unwrap();
    let switch_state = || {
        let log = setup().own("switches").unwrap().values(app, "app").unwrap();
        crate::switches::read(&log).unwrap().1
    };
    assert!(switch_state().values.is_empty());
    let done = real.yes(&cookie, &ask);
    assert_eq!(done.status, 200, "{}", done.body);
    done.has("<h1>Done</h1>");
    done.has("set switch <code>heading</code>");
    done.has("Back to switches");
    // Pressing Yes twice counts once.
    let again = real.yes(&cookie, &ask);
    assert_eq!(again.status, 200, "{}", again.body);
    again.has("<h1>Done</h1>");
    let log = setup().own("switches").unwrap().values(app, "app").unwrap();
    assert_eq!(log.latest().unwrap().unwrap().seen, 1);
    let active = real.get(&format!("/{app}/switches"), &cookie);
    assert_eq!(active.status, 200, "{}", active.body);
    active.has("Go on to 50% now");
    active.has("mon-fri");
    active.has("at 10%");
    active.has("Stop heading");
    active.has("Review change");
    // A stale page is refused.
    let stale = real.ask(&cookie, &start, &fields);
    assert_eq!(stale.status, 409, "{}", stale.body);
    stale.has("The switches have changed. Look again");
    // A login with State but not Share reads values and sees no change buttons.
    let ops =
        crate::logins::make_login(&real.home, "ops", &["--app", app, "--may", "state"]).unwrap();
    let ops_cookie = dash_web(
        real.address,
        "POST /ext/dashboard/login",
        DASH_OWN,
        &dash_form(&[("to", ""), ("login", &ops)]),
    )
    .cookie();
    let ops_page = real.get(&format!("/{app}/switches"), &ops_cookie);
    assert_eq!(ops_page.status, 200, "{}", ops_page.body);
    ops_page.has("heading");
    ops_page.lacks("Review change");
    ops_page.lacks("Stop heading");
    ops_page.lacks("Give it to all phones");
    ops_page.lacks("Take back the waiting change");
    let ops_token = ops_page.field("token");
    let seen = test_seen(&real.core, app).to_string();
    let denied = real.post(
        "/in.example/ask",
        &ops_cookie,
        &[
            ("token", &ops_token),
            ("seen", &seen),
            ("what", "switch-stop"),
            ("switch", "heading"),
        ],
    );
    assert_eq!(denied.status, 403, "{}", denied.body);
    // The next step keeps the rule and hours.
    let next = real.ask(
        &cookie,
        &active,
        &[("what", "switch-next"), ("switch", "heading")],
    );
    assert_eq!(next.status, 200, "{}", next.body);
    next.has("about 50 of 100");
    let done = real.yes(&cookie, &next);
    assert_eq!(done.status, 200, "{}", done.body);
    let active = real.get(&format!("/{app}/switches"), &cookie);
    active.has("at 50%");
    active.has("mon-fri");
    // Give it to all phones ends the plan and removes the rule and hours.
    let all = real.ask(
        &cookie,
        &active,
        &[("what", "switch-all"), ("switch", "heading")],
    );
    assert_eq!(all.status, 200, "{}", all.body);
    all.has("all 100 phones");
    let done = real.yes(&cookie, &all);
    assert_eq!(done.status, 200, "{}", done.body);
    let state = switch_state();
    let live = state.values.get("heading").unwrap().live.as_ref().unwrap();
    assert!(live.plan.rule.is_empty());
    assert!(live.plan.hours.is_none());
    assert_eq!(live.plan.shares, drip_server_core::Shares::all());
    // A scheduled change waits and cancel removes only it.
    let at = drip_release::when(NOW + 3600);
    let active = real.get(&format!("/{app}/switches"), &cookie);
    let waiting = real.ask(
        &cookie,
        &active,
        &[
            ("what", "switch-set"),
            ("switch", "heading"),
            ("value", "New"),
            ("share", "100"),
            ("at", &at),
        ],
    );
    assert_eq!(waiting.status, 200, "{}", waiting.body);
    waiting.has("waiting");
    let done = real.yes(&cookie, &waiting);
    assert_eq!(done.status, 200, "{}", done.body);
    let active = real.get(&format!("/{app}/switches"), &cookie);
    active.has("Take back the waiting change");
    let cancel = real.ask(
        &cookie,
        &active,
        &[("what", "switch-cancel"), ("switch", "heading")],
    );
    assert_eq!(cancel.status, 200, "{}", cancel.body);
    cancel.has("Only the waiting change is removed");
    let done = real.yes(&cookie, &cancel);
    assert_eq!(done.status, 200, "{}", done.body);
    let active = real.get(&format!("/{app}/switches"), &cookie);
    active.lacks("Take back the waiting change");
    // A newer release without the name keeps the old override clearable but not settable.
    real.publish(3);
    let old = real.get(&format!("/{app}/switches"), &cookie);
    assert_eq!(old.status, 200, "{}", old.body);
    old.has("The newest release has no switch");
    old.has("You can still clear the old value.");
    old.lacks("Review change");
    old.lacks("switch-set");
    let refused = real.ask(&cookie, &old, &fields);
    assert_eq!(refused.status, 422, "{}", refused.body);
    let stop = real.ask(
        &cookie,
        &old,
        &[("what", "switch-stop"), ("switch", "heading")],
    );
    assert_eq!(stop.status, 200, "{}", stop.body);
    stop.has("own default");
    let done = real.yes(&cookie, &stop);
    assert_eq!(done.status, 200, "{}", done.body);
    assert!(switch_state().values.is_empty());
}

#[test]
fn the_readme_own_page_example_compiles_and_answers() {
    use drip_server_core::{Builder, Response, is_app};
    use std::collections::BTreeMap;
    use std::sync::atomic::AtomicU64;
    let temp = Temp::new("readme-page");
    let home = temp.0.join("home");
    crate::new(&home).unwrap();
    let now = Arc::new(AtomicU64::new(NOW));
    let clock = now.clone();
    let core = Arc::new(
        Core::open_with_clock(
            Box::new(Folder::new(&temp.0.join("store")).unwrap()),
            move || clock.load(Ordering::SeqCst),
        )
        .unwrap(),
    );
    let (keys, key) = test_keys(&temp);
    let app = "in.example";
    let seen = test_owner(&core)
        .register(app, key.clone(), keys.second_public().unwrap())
        .unwrap()
        .seen;
    publish_build(&core, &keys, app, &key, seen);
    let login = crate::logins::make_login(&home, "ann", &["--app", app, "--may", "state"]).unwrap();
    let mut settings = Settings::read(&home).unwrap();
    settings.store = temp.0.join("store");
    settings.listen = "127.0.0.1:0".parse().unwrap();
    let setup = Setup::with_core(settings, core).unwrap();

    let runs: Arc<Mutex<BTreeMap<(String, String), u64>>> = Arc::new(Mutex::new(BTreeMap::new()));
    let seen = runs.clone();
    let counts = counts_with(move |message| {
        let mut runs = seen.lock().unwrap_or_else(|it| it.into_inner());
        runs.entry((message.app.clone(), message.id.clone()))
            .and_modify(|release| *release = (*release).max(message.release))
            .or_insert(message.release);
    });
    let page = move |builder: Builder, _setup: &Setup| -> Result<Builder, String> {
        let runs = runs.clone();
        Ok(builder.route("/ext/runs", move |request, caller| {
            let Some(caller) = caller else {
                return Ok(Response::new(
                    401,
                    "text/plain; charset=utf-8",
                    "This needs a login\n",
                ));
            };
            let path: Vec<&str> = request.path.iter().map(String::as_str).collect();
            let ["ext", "runs", app] = path.as_slice() else {
                return Ok(Response::new(
                    404,
                    "text/plain; charset=utf-8",
                    "Not found\n",
                ));
            };
            if !is_app(app) {
                return Ok(Response::new(
                    404,
                    "text/plain; charset=utf-8",
                    "Not found\n",
                ));
            }
            if !caller.may_app(app, drip_server_core::Action::State) {
                return Ok(Response::new(
                    403,
                    "text/plain; charset=utf-8",
                    "Permission denied\n",
                ));
            }
            let runs = runs.lock().unwrap_or_else(|it| it.into_inner());
            let mut body = String::new();
            for ((_, id), release) in runs.iter().filter(|((at, _), _)| at == app) {
                body.push_str(&format!("{id} is on release {release}\n"));
            }
            Ok(Response::new(200, "text/plain; charset=utf-8", body))
        }))
    };
    let running = setup
        .build(&[
            &logins, &previews, &plans, &counts, &stop_bad, &switches, &dashboard, &page,
        ])
        .unwrap()
        .start("127.0.0.1:0")
        .unwrap();
    let address = running.address;
    assert!(api(address, "GET", "/ext/runs/in.example", "", "", "").starts_with("HTTP/1.1 401 "));
    let body = counts_body(app, "2027-01-15", 1, "shop-42", "own");
    let answer = api(
        address,
        "POST",
        &format!("/ext/counts/{app}"),
        "",
        "text/plain",
        &body,
    );
    assert!(answer.starts_with("HTTP/1.1 200 "), "{answer}");
    let mut shown = String::new();
    for _ in 0..200 {
        let reply = api(address, "GET", "/ext/runs/in.example", &login, "", "");
        if reply.contains("shop-42 is on release 1") {
            shown = reply;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(shown.contains("shop-42 is on release 1"), "{shown}");
    assert!(shown.contains("Content-Type: text/plain"), "{shown}");
    let other = api(address, "GET", "/ext/runs/in.other", &login, "", "");
    assert!(other.starts_with("HTTP/1.1 403 "), "{other}");
    running.stop();
}

const TEST_ACTIONS: [drip_server_core::Action; 16] = [
    drip_server_core::Action::State,
    drip_server_core::Action::Events,
    drip_server_core::Action::Parts,
    drip_server_core::Action::Put,
    drip_server_core::Action::Register,
    drip_server_core::Action::Release,
    drip_server_core::Action::Override,
    drip_server_core::Action::Create,
    drip_server_core::Action::Give,
    drip_server_core::Action::Share,
    drip_server_core::Action::Defaults,
    drip_server_core::Action::Cancel,
    drip_server_core::Action::Stop,
    drip_server_core::Action::Revert,
    drip_server_core::Action::Preview,
    drip_server_core::Action::Advance,
];

fn test_owner(core: &Core) -> drip_server_core::Context<'_> {
    core.context("owner", &["*"], &["*"], &TEST_ACTIONS)
        .unwrap()
}

fn test_keys(temp: &Temp) -> (drip_release::Keys, drip_server_core::Key) {
    let keys = drip_release::Keys::new(&temp.0.join("keys"));
    keys.make_unprotected().unwrap();
    let key = drip_server_core::Key {
        turn: 0,
        public: keys.first_public().unwrap(),
    };
    (keys, key)
}

fn test_module(number: u64) -> Vec<u8> {
    drip_code::encode(&drip_code::Module {
        ints: vec![number as i64],
        ..Default::default()
    })
}

fn test_list(
    app: &str,
    key: &drip_server_core::Key,
    number: u64,
    module: &[u8],
    preview: Option<&str>,
) -> drip_engine::release::List {
    let file = drip_engine::release::File {
        name: drip_engine::release::sha256(module),
        size: module.len() as u32,
    };
    let mut list = drip_engine::release::List {
        app: app.into(),
        number,
        made_at: 1_800_000_000,
        key: key.clone(),
        files: vec![file],
        preview: preview.map(String::from),
        ..Default::default()
    };
    list.made_for = list.short_name();
    list
}

/// Releases the first build in the store and returns (seen, signed slip digest).
fn publish_build(
    core: &Arc<Core>,
    keys: &drip_release::Keys,
    app: &str,
    key: &drip_server_core::Key,
    seen: u64,
) -> (u64, drip_engine::release::Name) {
    use drip_engine::release::sha256;
    use drip_release::{Listed, Slip, Went};
    use drip_server_core::Part;
    let module = test_module(1);
    let list = test_list(app, key, 1, &module, None);
    let list_bytes = list.encode().unwrap();
    let list_name = sha256(&list_bytes);
    let engine = b"engine\n".to_vec();
    let engine_name = sha256(&engine);
    let slip = Slip {
        app: app.into(),
        number: 1,
        version: "1.0".into(),
        at: 1_800_000_000,
        by: "Ann".into(),
        lists: vec![Listed {
            list: list_name,
            went: Went::Inside,
        }],
        build: Some((1, list_name, engine_name)),
        ..Slip::default()
    };
    let signed = keys.signed(None, slip.encode().as_bytes()).unwrap();
    let owner = test_owner(core);
    owner
        .put(
            app,
            Part::File(drip_engine::release::sha256(&module)),
            &module,
        )
        .unwrap();
    owner.put(app, Part::Paper(list_name), &list_bytes).unwrap();
    owner.put(app, Part::Paper(engine_name), &engine).unwrap();
    let done = owner
        .release(app, seen, &signed, drip_server_core::Delivery::Default)
        .unwrap();
    (done.seen, sha256(&signed))
}

/// Sends an over-the-air release after `after`, with an optional preview and delivery.
#[allow(clippy::too_many_arguments)]
fn publish_air(
    core: &Arc<Core>,
    keys: &drip_release::Keys,
    app: &str,
    key: &drip_server_core::Key,
    seen: u64,
    number: u64,
    after: drip_engine::release::Name,
    preview: Option<&str>,
    delivery: drip_server_core::Delivery,
) -> (u64, drip_engine::release::Name) {
    use drip_engine::release::sha256;
    use drip_release::{Listed, Slip, Went};
    use drip_server_core::Part;
    let module = test_module(number);
    let list = test_list(app, key, number, &module, preview);
    let list_bytes = list.encode().unwrap();
    let list_name = sha256(&list_bytes);
    let signed_list = keys.signed(None, &list_bytes).unwrap();
    let signed_name = sha256(&signed_list);
    let slip = Slip {
        app: app.into(),
        number,
        version: format!("1.{}", number - 1),
        at: 1_800_000_000,
        by: "Ann".into(),
        after: Some(after),
        preview: preview.map(String::from),
        lists: vec![Listed {
            list: list_name,
            went: Went::Air(signed_name),
        }],
        ..Slip::default()
    };
    let signed = keys.signed(None, slip.encode().as_bytes()).unwrap();
    let owner = test_owner(core);
    owner
        .put(app, Part::File(sha256(&module)), &module)
        .unwrap();
    owner
        .put(app, Part::Paper(signed_name), &signed_list)
        .unwrap();
    let done = owner.release(app, seen, &signed, delivery).unwrap();
    (done.seen, sha256(&signed))
}

/// Sends an over-the-air release with a signed way back to an earlier release.
#[allow(clippy::too_many_arguments)]
fn publish_air_with_back(
    core: &Arc<Core>,
    keys: &drip_release::Keys,
    app: &str,
    key: &drip_server_core::Key,
    seen: u64,
    number: u64,
    after: drip_engine::release::Name,
    to: u64,
    delivery: drip_server_core::Delivery,
) -> (u64, drip_engine::release::Name) {
    use drip_engine::release::{File, WayBack, sha256};
    use drip_release::{Listed, Slip, Went};
    use drip_server_core::Part;
    let module = test_module(number);
    let list = test_list(app, key, number, &module, None);
    let list_bytes = list.encode().unwrap();
    let list_name = sha256(&list_bytes);
    let signed_list = keys.signed(None, &list_bytes).unwrap();
    let signed_name = sha256(&signed_list);
    let mut back = list.clone();
    let previous = test_module(to);
    back.files = vec![File {
        name: sha256(&previous),
        size: previous.len() as u32,
    }];
    back.way_back = Some(WayBack { from: number, to });
    let back_bytes = back.encode().unwrap();
    let back_name = sha256(&back_bytes);
    let back_signed = keys.signed(None, &back_bytes).unwrap();
    let back_signed_name = sha256(&back_signed);
    let slip = Slip {
        app: app.into(),
        number,
        version: format!("1.{}", number - 1),
        at: 1_800_000_000,
        by: "Ann".into(),
        after: Some(after),
        lists: vec![Listed {
            list: list_name,
            went: Went::Air(signed_name),
        }],
        ways_back: vec![(back_name, back_signed_name)],
        ..Slip::default()
    };
    let signed = keys.signed(None, slip.encode().as_bytes()).unwrap();
    let owner = test_owner(core);
    owner
        .put(app, Part::File(sha256(&module)), &module)
        .unwrap();
    owner
        .put(app, Part::Paper(signed_name), &signed_list)
        .unwrap();
    owner
        .put(app, Part::Paper(back_signed_name), &back_signed)
        .unwrap();
    let done = owner.release(app, seen, &signed, delivery).unwrap();
    (done.seen, sha256(&signed))
}

fn test_channel(core: &Core, app: &str, channel: &str) -> drip_server_core::Channel {
    let owner = test_owner(core);
    match owner
        .state(drip_server_core::Query::Channel(app, channel))
        .unwrap()
    {
        drip_server_core::View::Channel { channel, .. } => *channel,
        _ => unreachable!(),
    }
}

fn test_seen(core: &Core, app: &str) -> u64 {
    let owner = test_owner(core);
    match owner.state(drip_server_core::Query::App(app)).unwrap() {
        drip_server_core::View::App { seen, .. } => seen,
        _ => unreachable!(),
    }
}

fn run_plans(core: &Arc<Core>) {
    let caller = core
        .context(
            "the plan",
            &["*"],
            &["*"],
            &[
                drip_server_core::Action::State,
                drip_server_core::Action::Advance,
            ],
        )
        .unwrap();
    crate::plans::advance_due(&caller);
}

#[test]
fn plans_advance_one_step_at_a_time_and_two_servers_do_each_step_once() {
    use drip_engine::release::Rule;
    use drip_server_core::{Delivery, Folder, Rollout, Shares};
    use std::sync::atomic::AtomicU64;

    let temp = Temp::new("plans-race");
    let now = Arc::new(AtomicU64::new(1_800_000_000));
    let store_path = temp.0.join("store");
    let clock = now.clone();
    let core = Arc::new(
        Core::open_with_clock(Box::new(Folder::new(&store_path).unwrap()), move || {
            clock.load(Ordering::SeqCst)
        })
        .unwrap(),
    );
    let (keys, key) = test_keys(&temp);
    let app = "in.example";
    let second = keys.second_public().unwrap();
    let seen = test_owner(&core)
        .register(app, key.clone(), second)
        .unwrap()
        .seen;
    let (seen, build_slip) = publish_build(&core, &keys, app, &key, seen);
    let rollout = Rollout {
        shares: Shares::read("10, 50 after 1m, 80 after 1m, 100 after 1m").unwrap(),
        rule: Rule::all(),
        hours: None,
        at: None,
    };
    let (seen, _) = publish_air(
        &core,
        &keys,
        app,
        &key,
        seen,
        2,
        build_slip,
        None,
        Delivery::With(rollout),
    );
    assert_eq!(test_channel(&core, app, "main").going.unwrap().share, 10);

    // After the server was away for an hour, only one step runs, and the next waits from now.
    now.store(1_800_003_600, Ordering::SeqCst);
    run_plans(&core);
    let channel = test_channel(&core, app, "main");
    let going = channel.going.as_ref().unwrap();
    assert_eq!(going.share, 50);
    assert_eq!(going.since, 1_800_003_600);
    assert_eq!(test_seen(&core, app), seen + 1);

    // Two servers on one store do the next step once.
    now.store(1_800_003_660, Ordering::SeqCst);
    let store_path2 = store_path.clone();
    let clock2 = now.clone();
    let core2 = Arc::new(
        Core::open_with_clock(Box::new(Folder::new(&store_path2).unwrap()), move || {
            clock2.load(Ordering::SeqCst)
        })
        .unwrap(),
    );
    let barrier = std::sync::Barrier::new(2);
    std::thread::scope(|scope| {
        for core in [&core, &core2] {
            let barrier = &barrier;
            scope.spawn(move || {
                let caller = core
                    .context(
                        "the plan",
                        &["*"],
                        &["*"],
                        &[
                            drip_server_core::Action::State,
                            drip_server_core::Action::Advance,
                        ],
                    )
                    .unwrap();
                barrier.wait();
                crate::plans::advance_due(&caller);
            });
        }
    });
    assert_eq!(test_channel(&core, app, "main").going.unwrap().share, 80);
    assert_eq!(test_seen(&core, app), seen + 2);

    // The last step waits its minute after the one before, also after another pause.
    now.store(1_800_003_720, Ordering::SeqCst);
    run_plans(&core);
    assert_eq!(test_channel(&core, app, "main").at(), 2);
    assert_eq!(test_seen(&core, app), seen + 3);
}

#[test]
fn plan_steps_wait_for_the_hours_of_the_plan() {
    use drip_engine::release::Rule;
    use drip_server_core::{Delivery, Folder, Hours, Rollout, Shares};
    use std::sync::atomic::AtomicU64;

    let temp = Temp::new("plans-hours");
    let now = Arc::new(AtomicU64::new(1_800_000_000));
    let clock = now.clone();
    let core = Arc::new(
        Core::open_with_clock(
            Box::new(Folder::new(&temp.0.join("store")).unwrap()),
            move || clock.load(Ordering::SeqCst),
        )
        .unwrap(),
    );
    let (keys, key) = test_keys(&temp);
    let app = "in.example";
    let second = keys.second_public().unwrap();
    let seen = test_owner(&core)
        .register(app, key.clone(), second)
        .unwrap()
        .seen;
    let (seen, build_slip) = publish_build(&core, &keys, app, &key, seen);
    let rollout = Rollout {
        shares: Shares::read("10, 100 after 1m").unwrap(),
        rule: Rule::all(),
        hours: Hours::read("mon-fri 9-17 UTC", 0).unwrap(),
        at: None,
    };
    publish_air(
        &core,
        &keys,
        app,
        &key,
        seen,
        2,
        build_slip,
        None,
        Delivery::With(rollout),
    );
    // Friday 08:02 UTC, before the working hours: the step is due but waits.
    now.store(1_800_000_120, Ordering::SeqCst);
    run_plans(&core);
    assert_eq!(test_channel(&core, app, "main").going.unwrap().share, 10);
    // Saturday 10:00 UTC: still not allowed.
    now.store(1_800_093_600, Ordering::SeqCst);
    run_plans(&core);
    assert_eq!(test_channel(&core, app, "main").going.unwrap().share, 10);
    // Monday 08:59 UTC: one minute early.
    now.store(1_800_262_740, Ordering::SeqCst);
    run_plans(&core);
    assert_eq!(test_channel(&core, app, "main").going.unwrap().share, 10);
    // Monday 09:00 UTC: allowed, and the step waits from when it actually ran.
    now.store(1_800_262_800, Ordering::SeqCst);
    run_plans(&core);
    assert_eq!(test_channel(&core, app, "main").at(), 2);
}

fn api(
    address: std::net::SocketAddr,
    method: &str,
    path: &str,
    token: &str,
    kind: &str,
    body: &str,
) -> String {
    let mut head = format!("{method} {path} HTTP/1.1\r\nHost: x\r\n");
    if !token.is_empty() {
        head.push_str(&format!("Authorization: Bearer {token}\r\n"));
    }
    if !body.is_empty() {
        head.push_str(&format!(
            "Content-Type: {kind}\r\nContent-Length: {}\r\n",
            body.len()
        ));
    }
    head.push_str("Connection: close\r\n\r\n");
    head.push_str(body);
    http(address, &head)
}

#[test]
fn a_limited_login_is_refused_by_every_other_operation() {
    use drip_engine::release::sha256;
    use drip_server_core::{Command, Folder};
    use std::sync::atomic::AtomicU64;

    let temp = Temp::new("limited-operations");
    let home = temp.0.join("home");
    crate::new(&home).unwrap();
    let now = Arc::new(AtomicU64::new(1_800_000_000));
    let clock = now.clone();
    let core = Arc::new(
        Core::open_with_clock(
            Box::new(Folder::new(&temp.0.join("store")).unwrap()),
            move || clock.load(Ordering::SeqCst),
        )
        .unwrap(),
    );
    let (keys, key) = test_keys(&temp);
    let app = "in.example";
    let second = keys.second_public().unwrap();
    let seen = test_owner(&core)
        .register(app, key.clone(), second.clone())
        .unwrap()
        .seen;
    let (seen, build_slip) = publish_build(&core, &keys, app, &key, seen);
    publish_air(
        &core,
        &keys,
        app,
        &key,
        seen,
        2,
        build_slip,
        None,
        drip_server_core::Delivery::Default,
    );
    test_owner(&core)
        .change(app, test_seen(&core, app), "beta", Command::Create, "test")
        .unwrap();
    let mut settings = Settings::read(&home).unwrap();
    settings.store = temp.0.join("store");
    settings.listen = "127.0.0.1:0".parse().unwrap();
    let setup = Setup::with_core(settings, core.clone()).unwrap();
    let running = setup
        .build(&[&logins])
        .unwrap()
        .start("127.0.0.1:0")
        .unwrap();
    let address = running.address;
    let hex = |bytes: &[u8]| {
        bytes
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    };
    let put_hash = sha256(b"limited put").to_string();
    let register = format!(
        r#"{{"turn":0,"first":"{}","second":"{}"}}"#,
        hex(&key.public),
        hex(&second)
    );
    let change = |command: &str| format!(r#"{{"seen":0,"channel":"main","command":"{command}"}}"#);
    let operations: Vec<(&str, String, String, &str, String, &str)> = vec![
        (
            "state",
            "GET".into(),
            format!("/v1/state/{app}"),
            "",
            String::new(),
            "state",
        ),
        (
            "events",
            "POST".into(),
            format!("/v1/events/{app}"),
            "application/json",
            r#"{"limit":1}"#.into(),
            "events",
        ),
        (
            "parts",
            "POST".into(),
            format!("/v1/parts/{app}"),
            "application/json",
            r#"{"missing":[]}"#.into(),
            "parts",
        ),
        (
            "put",
            "PUT".into(),
            format!("/v1/put/{app}/paper/{put_hash}"),
            "application/octet-stream",
            "limited put".into(),
            "put",
        ),
        (
            "register",
            "POST".into(),
            format!("/v1/register/{app}"),
            "application/json",
            register,
            "register",
        ),
        (
            "release",
            "POST".into(),
            format!("/v1/release/{app}/0"),
            "application/octet-stream",
            "x".into(),
            "release",
        ),
        (
            "change stop",
            "POST".into(),
            format!("/v1/change/{app}"),
            "application/json",
            change("stop"),
            "stop",
        ),
        (
            "change share",
            "POST".into(),
            format!("/v1/change/{app}"),
            "application/json",
            r#"{"seen":0,"channel":"main","command":"share","rollout":"100"}"#.into(),
            "share",
        ),
    ];
    for (index, (name, method, path, kind, body, word)) in operations.into_iter().enumerate() {
        let other_word = if word == "state" { "stop" } else { "state" };
        let allowed = crate::logins::make_login(
            &home,
            &format!("allow{index}"),
            &["--app", app, "--may", word],
        )
        .unwrap();
        let denied = crate::logins::make_login(
            &home,
            &format!("deny{index}"),
            &["--app", app, "--may", other_word],
        )
        .unwrap();
        let refused = api(address, &method, &path, &denied, kind, &body);
        assert!(
            refused.starts_with("HTTP/1.1 403 "),
            "{name} denied: {refused}"
        );
        let answer = api(address, &method, &path, &allowed, kind, &body);
        assert!(
            !answer.starts_with("HTTP/1.1 401 ") && !answer.starts_with("HTTP/1.1 403 "),
            "{name} allowed: {answer}"
        );
        if name == "state"
            || name == "events"
            || name == "parts"
            || name == "put"
            || name == "register"
        {
            assert!(answer.starts_with("HTTP/1.1 200 "), "{name}: {answer}");
        }
    }
}

#[test]
fn a_limited_login_sees_only_its_own_app_and_channel() {
    use drip_server_core::Folder;
    use std::sync::atomic::AtomicU64;

    let temp = Temp::new("limited-scope");
    let home = temp.0.join("home");
    crate::new(&home).unwrap();
    let now = Arc::new(AtomicU64::new(1_800_000_000));
    let clock = now.clone();
    let core = Arc::new(
        Core::open_with_clock(
            Box::new(Folder::new(&temp.0.join("store")).unwrap()),
            move || clock.load(Ordering::SeqCst),
        )
        .unwrap(),
    );
    let (keys, key) = test_keys(&temp);
    let app = "in.example";
    let second = keys.second_public().unwrap();
    let seen = test_owner(&core)
        .register(app, key.clone(), second)
        .unwrap()
        .seen;
    let (seen, build_slip) = publish_build(&core, &keys, app, &key, seen);
    publish_air(
        &core,
        &keys,
        app,
        &key,
        seen,
        2,
        build_slip,
        None,
        drip_server_core::Delivery::Default,
    );
    let beta = test_owner(&core)
        .change(
            app,
            test_seen(&core, app),
            "beta",
            drip_server_core::Command::Create,
            "test",
        )
        .unwrap();
    assert_eq!(beta.seen, test_seen(&core, app));
    let mut settings = Settings::read(&home).unwrap();
    settings.store = temp.0.join("store");
    settings.listen = "127.0.0.1:0".parse().unwrap();
    let setup = Setup::with_core(settings, core.clone()).unwrap();
    let running = setup
        .build(&[&logins])
        .unwrap()
        .start("127.0.0.1:0")
        .unwrap();
    let address = running.address;
    let limited = crate::logins::make_login(
        &home,
        "scoped",
        &[
            "--app",
            app,
            "--channel",
            "main",
            "--may",
            "state,share,stop",
        ],
    )
    .unwrap();
    let get = |path: &str| api(address, "GET", path, &limited, "", "");
    assert!(get("/v1/state").starts_with("HTTP/1.1 200 "));
    assert!(get(&format!("/v1/state/{app}")).starts_with("HTTP/1.1 403 "));
    assert!(get(&format!("/v1/state/{app}/main")).starts_with("HTTP/1.1 200 "));
    assert!(get(&format!("/v1/state/{app}/beta")).starts_with("HTTP/1.1 403 "));
    assert!(get("/v1/state/in.other/main").starts_with("HTTP/1.1 403 "));
    let body = r#"{"seen":0,"channel":"beta","command":"stop"}"#;
    let beta_stop = api(
        address,
        "POST",
        &format!("/v1/change/{app}"),
        &limited,
        "application/json",
        body,
    );
    assert!(beta_stop.starts_with("HTTP/1.1 403 "), "{beta_stop}");
    let body = r#"{"seen":0,"channel":"main","command":"stop"}"#;
    let main_stop = api(
        address,
        "POST",
        &format!("/v1/change/{app}"),
        &limited,
        "application/json",
        body,
    );
    assert!(main_stop.starts_with("HTTP/1.1 409 "), "{main_stop}");
    // An app outside the login doesn't appear in its app list.
    let other_keys = drip_release::Keys::new(&temp.0.join("other-keys"));
    other_keys.make_unprotected().unwrap();
    let other_seen = test_owner(&core)
        .register(
            "in.other",
            drip_server_core::Key {
                turn: 0,
                public: other_keys.first_public().unwrap(),
            },
            other_keys.second_public().unwrap(),
        )
        .unwrap()
        .seen;
    assert_eq!(other_seen, 1);
    let listed = get("/v1/state");
    assert!(
        listed.contains(app) && !listed.contains("in.other"),
        "{listed}"
    );
    running.stop();
}

#[test]
fn each_part_can_be_left_out_without_breaking_the_others() {
    let temp = Temp::new("parts");
    let home = temp.0.join("home");
    crate::new(&home).unwrap();
    let login = crate::logins::make_login(&home, "ann", &[]).unwrap();
    let mut settings = Settings::read(&home).unwrap();
    settings.listen = "127.0.0.1:0".parse().unwrap();
    let cases: [(&str, Vec<Part<'_>>); 7] = [
        ("none", vec![]),
        ("logins", vec![&logins]),
        ("previews", vec![&previews]),
        ("plans", vec![&plans]),
        ("counts", vec![&counts]),
        ("stop_bad", vec![&stop_bad]),
        ("all", vec![&logins, &previews, &plans, &counts, &stop_bad]),
    ];
    for (name, parts) in cases {
        let setup = Setup::new(settings.clone()).unwrap();
        let running = setup.build(&parts).unwrap().start("127.0.0.1:0").unwrap();
        let address = running.address;
        let page = http(
            address,
            "GET /ext/preview/in.example/never HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n",
        );
        assert!(page.starts_with("HTTP/1.1 404 "), "{name}: {page}");
        let state = api(address, "GET", "/v1/state", &login, "", "");
        let wants_login = matches!(name, "logins" | "all");
        if wants_login {
            assert!(state.starts_with("HTTP/1.1 200 "), "{name}: {state}");
        } else {
            assert!(state.starts_with("HTTP/1.1 401 "), "{name}: {state}");
        }
        let counts_page = api(address, "GET", "/ext/counts/in.example", "", "", "");
        let has_counts = matches!(name, "counts" | "all");
        if has_counts {
            assert!(
                counts_page.starts_with("HTTP/1.1 401 "),
                "{name}: {counts_page}"
            );
        } else {
            assert!(
                counts_page.starts_with("HTTP/1.1 404 "),
                "{name}: {counts_page}"
            );
        }
        let stop = api(address, "GET", "/ext/stop_bad/in.example/main", "", "", "");
        let has_stop = matches!(name, "stop_bad" | "all");
        if has_stop {
            assert!(stop.starts_with("HTTP/1.1 401 "), "{name}: {stop}");
        } else {
            assert!(stop.starts_with("HTTP/1.1 404 "), "{name}: {stop}");
        }
        running.stop();
    }
}

#[test]
fn check_reports_missing_and_damaged_files_without_changing_them() {
    use drip_engine::release::sha256;
    use drip_server_core::Folder;
    use std::sync::atomic::AtomicU64;

    let temp = Temp::new("check-damage");
    let home = temp.0.join("home");
    crate::new(&home).unwrap();
    let settings = Settings::read(&home).unwrap();
    let now = Arc::new(AtomicU64::new(1_800_000_000));
    let clock = now.clone();
    let core = Arc::new(
        Core::open_with_clock(Box::new(Folder::new(&settings.store).unwrap()), move || {
            clock.load(Ordering::SeqCst)
        })
        .unwrap(),
    );
    let (keys, key) = test_keys(&temp);
    let app = "in.example";
    let second = keys.second_public().unwrap();
    let seen = test_owner(&core)
        .register(app, key.clone(), second)
        .unwrap()
        .seen;
    let (seen, build_slip) = publish_build(&core, &keys, app, &key, seen);
    publish_air(
        &core,
        &keys,
        app,
        &key,
        seen,
        2,
        build_slip,
        None,
        drip_server_core::Delivery::Default,
    );
    let module = test_module(1);
    let name = sha256(&module).to_string();
    let plain = settings.store.join(format!("files/{name}"));
    let packed = settings.store.join(format!("files/{name}.gz"));
    let _ = std::fs::remove_file(&packed);
    let was = std::fs::read(&plain).unwrap();
    assert_eq!(was, module);
    std::fs::remove_file(&plain).unwrap();
    let why = crate::check::check(&home).unwrap_err();
    assert!(why.contains(&format!("files/{name} is missing")), "{why}");
    assert!(!plain.exists());
    std::fs::write(&plain, b"not the module").unwrap();
    let why = crate::check::check(&home).unwrap_err();
    assert!(why.contains(&format!("{name} is damaged")), "{why}");
    assert_eq!(std::fs::read(&plain).unwrap(), b"not the module");
    std::fs::write(&plain, &module).unwrap();
    crate::check::check(&home).unwrap();
}

/// The raw status and body of one request over loopback, for binary answers.
fn raw_http(
    address: std::net::SocketAddr,
    method: &str,
    path: &str,
    headers: &str,
    body: &[u8],
) -> (u16, Vec<u8>) {
    use std::io::{Read, Write};
    let mut stream = std::net::TcpStream::connect(address).unwrap();
    stream
        .set_read_timeout(Some(std::time::Duration::from_secs(20)))
        .unwrap();
    let head = format!(
        "{method} {path} HTTP/1.1\r\nHost: x\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(&[head.as_bytes(), body].concat()).unwrap();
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

fn cookie_secret(cookie: &str) -> String {
    cookie
        .trim()
        .strip_prefix("Cookie: __Host-drip=")
        .unwrap()
        .to_string()
}

#[test]
fn dashboard_left_out_gives_nothing() {
    use std::sync::atomic::AtomicU64;
    let temp = Temp::new("dash-off");
    let home = temp.0.join("home");
    crate::new(&home).unwrap();
    let token = crate::logins::make_login(&home, "owner", &[]).unwrap();
    let mut settings = Settings::read(&home).unwrap();
    settings.listen = "127.0.0.1:0".parse().unwrap();
    let now = Arc::new(AtomicU64::new(NOW));
    let clock = now.clone();
    let core = Arc::new(
        Core::open_with_clock(
            Box::new(Folder::new(&home.join("store")).unwrap()),
            move || clock.load(Ordering::SeqCst),
        )
        .unwrap(),
    );
    let setup = Setup::with_core(settings, core).unwrap();
    let running = setup
        .build(&[&logins])
        .unwrap()
        .start("127.0.0.1:0")
        .unwrap();
    let address = running.address;
    let nothing = http(
        address,
        "GET /nothing HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n",
    );
    assert!(nothing.starts_with("HTTP/1.1 404 "));
    for path in [
        "/",
        "/ext/dashboard",
        "/ext/dashboard/style",
        "/ext/dashboard/login",
        "/ext/dashboard/in.example",
        "/ext/dashboard/in.example/releases",
    ] {
        let got = http(
            address,
            &format!("GET {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n"),
        );
        assert_eq!(got, nothing, "{path}");
    }
    let form = dash_form(&[("to", ""), ("login", &token)]);
    let request = format!(
        "POST /ext/dashboard/login HTTP/1.1\r\nHost: x\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{form}",
        form.len()
    );
    let got = http(address, &request);
    assert!(!got.starts_with("HTTP/1.1 303 "), "{got}");
    assert!(!got.to_ascii_lowercase().contains("set-cookie"), "{got}");
    assert!(!got.contains("Log in"), "{got}");
    assert!(!home.join("store/own/dashboard").exists());
}

#[test]
fn a_foreign_page_can_do_nothing() {
    let real = DashServer::new("dash-foreign");
    let cookie = real.login();
    let page = real.get("/in.example", &cookie);
    let token = page.field("token");
    let ben_login = crate::logins::make_login(&real.home, "ben", &[]).unwrap();
    let ben_cookie = dash_web(
        real.address,
        "POST /ext/dashboard/login",
        DASH_OWN,
        &dash_form(&[("to", ""), ("login", &ben_login)]),
    )
    .cookie();
    let ben_token = real.get("/in.example", &ben_cookie).field("token");

    let logout = |cookie: &str, headers: &str, body: &str| {
        dash_web(
            real.address,
            "POST /ext/dashboard/logout",
            &format!("{headers}{cookie}"),
            body,
        )
    };
    for bad in ["", "a=b&a=b", "token", "token=%", "token=%zz", "token=%ff"] {
        let got = logout(&cookie, DASH_OWN, bad);
        assert_eq!(got.status, 400, "{bad}: {}", got.body);
    }
    assert_eq!(logout(&cookie, DASH_OWN, "a=b").status, 403);
    assert_eq!(
        logout(&cookie, DASH_OWN, &dash_form(&[("token", &ben_token)])).status,
        403
    );
    let put = dash_web(
        real.address,
        "PUT /ext/dashboard/logout",
        &format!("{DASH_OWN}{cookie}"),
        &dash_form(&[("token", &token)]),
    );
    assert_eq!(put.status, 403);
    let foreign_login = dash_web(
        real.address,
        "POST /ext/dashboard/login",
        "Sec-Fetch-Site: cross-site\r\n",
        &dash_form(&[("to", ""), ("login", &real.token)]),
    );
    assert_eq!(foreign_login.status, 403);
    assert!(foreign_login.header("Set-Cookie").is_none());
    let missing = dash_web(
        real.address,
        "POST /ext/dashboard/login",
        DASH_OWN,
        &dash_form(&[("to", "")]),
    );
    assert_eq!(missing.status, 400);
    // After all of that the session is still there, and its own token ends it.
    assert_eq!(real.get("/in.example", &cookie).status, 200);
    assert_eq!(
        logout(&cookie, DASH_OWN, &dash_form(&[("token", &token)])).status,
        303
    );
}

#[test]
fn any_bytes_are_a_form_or_none() {
    let text = [("a", "x y&=%+é"), ("b", "")];
    let good = crate::dashboard::fields(dash_form(&text).as_bytes()).unwrap();
    assert_eq!(
        good,
        text.map(|it| (it.0.to_string(), it.1.to_string())).into()
    );
    let begin = dash_form(&[
        ("token", "0a%"),
        ("share", "10, 50 after 6h"),
        ("channel", "é"),
    ]);
    for seed in 0..50_000 {
        let _ = crate::dashboard::fields(&drip_fuzz::damage(begin.as_bytes(), seed));
    }
}

#[test]
fn wrong_logins_never_keep_the_owner_out() {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::thread;
    use std::time::{Duration, Instant};
    let real = DashServer::new("dash-tries");
    let address = real.address;
    let ends = AtomicBool::new(false);
    let (waited, refused) = (AtomicUsize::new(0), AtomicUsize::new(0));
    thread::scope(|scope| {
        for _ in 0..3 * crate::dashboard::TRIES {
            scope.spawn(|| {
                while !ends.load(Ordering::SeqCst) {
                    let begin = Instant::now();
                    let got = dash_web(
                        address,
                        "POST /ext/dashboard/login",
                        DASH_OWN,
                        &dash_form(&[("to", ""), ("login", "owner:0")]),
                    );
                    if got.status == 503 {
                        got.has("Too many wrong logins are here");
                        refused.fetch_add(1, Ordering::SeqCst);
                        thread::sleep(Duration::from_millis(50));
                    } else {
                        assert!(is_login_page(&got), "{}", got.body);
                        assert!(
                            begin.elapsed() >= Duration::from_millis(900),
                            "{:?}",
                            begin.elapsed()
                        );
                        waited.fetch_add(1, Ordering::SeqCst);
                    }
                }
            });
        }
        while refused.load(Ordering::SeqCst) == 0 {
            thread::sleep(Duration::from_millis(5));
        }
        let begin = Instant::now();
        for _ in 0..10 {
            let got = dash_web(
                address,
                "POST /ext/dashboard/login",
                DASH_OWN,
                &dash_form(&[("to", ""), ("login", &real.token)]),
            );
            assert_eq!(got.status, 303, "{}", got.body);
        }
        let took = begin.elapsed();
        ends.store(true, Ordering::SeqCst);
        assert!(took < Duration::from_secs(5), "{took:?}");
    });
    assert!(waited.into_inner() >= crate::dashboard::TRIES);
}

#[test]
fn behind_warning_shows_in_dashboard_after_limit() {
    use drip_engine::release::Rule;
    use drip_server_core::{Delivery, Rollout, Shares};
    use std::sync::atomic::AtomicU64;
    let temp = Temp::new("dash-behind");
    let home = temp.0.join("home");
    crate::new(&home).unwrap();
    let login = crate::logins::make_login(&home, "owner", &[]).unwrap();
    let past = NOW - 35 * 86_400;
    let clock = Arc::new(AtomicU64::new(past));
    let now = clock.clone();
    let core = Arc::new(
        Core::open_with_clock(
            Box::new(Folder::new(&home.join("store")).unwrap()),
            move || now.load(Ordering::SeqCst),
        )
        .unwrap(),
    );
    let (keys, key) = test_keys(&temp);
    let app = "in.example";
    let seen = test_owner(&core)
        .register(app, key.clone(), keys.second_public().unwrap())
        .unwrap()
        .seen;
    let (seen, build_slip) = publish_build(&core, &keys, app, &key, seen);
    publish_air(
        &core,
        &keys,
        app,
        &key,
        seen,
        2,
        build_slip,
        None,
        Delivery::With(Rollout {
            shares: Shares::all(),
            rule: Rule::parse("android 12..").unwrap(),
            hours: None,
            at: None,
        }),
    );
    clock.store(NOW, Ordering::SeqCst);
    let mut settings = Settings::read(&home).unwrap();
    settings.listen = "127.0.0.1:0".parse().unwrap();
    let setup = Setup::with_core(settings, core).unwrap();
    let running = setup
        .build(&[&logins, &dashboard])
        .unwrap()
        .start("127.0.0.1:0")
        .unwrap();
    let address = running.address;
    let logged = dash_web(
        address,
        "POST /ext/dashboard/login",
        DASH_OWN,
        &dash_form(&[("to", ""), ("login", &login)]),
    );
    assert_eq!(logged.status, 303, "{}", logged.body);
    let cookie = logged.cookie();
    let expected = "Warning: phones of <code>main</code> outside of the rule have had nothing new for 35 days (still on release 1, version 1.0)";
    let overview = dash_web(address, "GET /ext/dashboard", &cookie, "");
    assert_eq!(overview.status, 200, "{}", overview.body);
    overview.has(expected);
    let app_page = dash_web(address, &format!("GET /ext/dashboard/{app}"), &cookie, "");
    assert_eq!(app_page.status, 200, "{}", app_page.body);
    app_page.has(expected);
}

#[test]
fn dashboard_sessions_end_and_live_in_the_store() {
    use std::sync::atomic::AtomicU64;
    let temp = Temp::new("dash-session");
    let home = temp.0.join("home");
    crate::new(&home).unwrap();
    let token = crate::logins::make_login(&home, "owner", &[]).unwrap();
    let mut settings = Settings::read(&home).unwrap();
    settings.listen = "127.0.0.1:0".parse().unwrap();
    let clock = Arc::new(AtomicU64::new(NOW));
    let tick1 = clock.clone();
    let core1 = Arc::new(
        Core::open_with_clock(
            Box::new(Folder::new(&home.join("store")).unwrap()),
            move || tick1.load(Ordering::SeqCst),
        )
        .unwrap(),
    );
    let setup1 = Setup::with_core(settings.clone(), core1).unwrap();
    let running1 = setup1
        .build(&[&logins, &dashboard])
        .unwrap()
        .start("127.0.0.1:0")
        .unwrap();
    let at1 = running1.address;
    let login_form = |token: &str| dash_form(&[("to", ""), ("login", token)]);
    let got1 = dash_web(
        at1,
        "POST /ext/dashboard/login",
        DASH_OWN,
        &login_form(&token),
    );
    let got2 = dash_web(
        at1,
        "POST /ext/dashboard/login",
        DASH_OWN,
        &login_form(&token),
    );
    assert_eq!((got1.status, got2.status), (303, 303));
    let (cookie1, cookie2) = (got1.cookie(), got2.cookie());
    assert_ne!(cookie1, cookie2);
    assert_eq!(
        dash_web(at1, "GET /ext/dashboard", &cookie1, "").status,
        200
    );
    assert_eq!(
        dash_web(at1, "GET /ext/dashboard", &cookie2, "").status,
        200
    );
    // The button ends this session only.
    let page1 = dash_web(at1, "GET /ext/dashboard", &cookie1, "");
    let out = dash_web(
        at1,
        "POST /ext/dashboard/logout",
        &format!("{DASH_OWN}{cookie1}"),
        &dash_form(&[("token", &page1.field("token"))]),
    );
    assert_eq!(out.status, 303);
    assert!(out.header("Set-Cookie").unwrap().contains("Max-Age=0"));
    assert!(is_login_page(&dash_web(
        at1,
        "GET /ext/dashboard",
        &cookie1,
        ""
    )));
    assert_eq!(
        dash_web(at1, "GET /ext/dashboard", &cookie2, "").status,
        200
    );

    // Another program with the same store knows the session, and its logout counts here.
    let tick2 = clock.clone();
    let core2 = Arc::new(
        Core::open_with_clock(
            Box::new(Folder::new(&home.join("store")).unwrap()),
            move || tick2.load(Ordering::SeqCst),
        )
        .unwrap(),
    );
    let setup2 = Setup::with_core(Settings::read(&home).unwrap(), core2).unwrap();
    let running2 = setup2
        .build(&[&logins, &dashboard])
        .unwrap()
        .start("127.0.0.1:0")
        .unwrap();
    let at2 = running2.address;
    let page2 = dash_web(at2, "GET /ext/dashboard", &cookie2, "");
    assert_eq!(page2.status, 200, "{}", page2.body);
    let out = dash_web(
        at2,
        "POST /ext/dashboard/logout",
        &format!("{DASH_OWN}{cookie2}"),
        &dash_form(&[("token", &page2.field("token"))]),
    );
    assert_eq!(out.status, 303);
    assert!(is_login_page(&dash_web(
        at1,
        "GET /ext/dashboard",
        &cookie2,
        ""
    )));

    // A session ends after seven days, and corrupt files are no session either.
    let got3 = dash_web(
        at1,
        "POST /ext/dashboard/login",
        DASH_OWN,
        &login_form(&token),
    );
    let cookie3 = got3.cookie();
    let secret3 = cookie_secret(&cookie3);
    let folder = home.join("store/own/dashboard/sessions");
    let hash3 = drip_engine::release::sha256(secret3.as_bytes()).to_string();
    let file3 = folder.join(&hash3);
    let text = std::fs::read_to_string(&file3).unwrap();
    assert!(!text.contains(&secret3));
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
    clock.store(NOW + 7 * 86_400, Ordering::SeqCst);
    assert!(is_login_page(&dash_web(
        at1,
        "GET /ext/dashboard",
        &cookie3,
        ""
    )));
    let got4 = dash_web(
        at1,
        "POST /ext/dashboard/login",
        DASH_OWN,
        &login_form(&token),
    );
    assert_eq!(got4.status, 303);
    let cookie4 = got4.cookie();
    let names: Vec<String> = std::fs::read_dir(&folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(names.len(), 1);
    assert!(!names.contains(&hash3));
    let secret4 = cookie_secret(&cookie4);
    let hash4 = drip_engine::release::sha256(secret4.as_bytes()).to_string();
    std::fs::write(folder.join(&hash4), b"owner 0 99999999999\n").unwrap();
    assert!(is_login_page(&dash_web(
        at1,
        "GET /ext/dashboard",
        &cookie4,
        ""
    )));
    let got5 = dash_web(
        at1,
        "POST /ext/dashboard/login",
        DASH_OWN,
        &login_form(&token),
    );
    assert_eq!(got5.status, 303);
    let cookie5 = got5.cookie();
    let names: Vec<String> = std::fs::read_dir(&folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(names.len(), 1);
    assert!(!names.contains(&hash4));
    // Removing and making the same name again invalidates sessions that are already there.
    crate::logins::command_logout(&home, "owner").unwrap();
    let _new_token = crate::logins::make_login(&home, "owner", &[]).unwrap();
    assert!(is_login_page(&dash_web(
        at1,
        "GET /ext/dashboard",
        &cookie5,
        ""
    )));
    running2.stop();
    running1.stop();
}

#[test]
fn the_text_of_a_release_stays_text() {
    use drip_engine::release::sha256;
    use drip_release::{Listed, Slip, Went};
    let mut real = DashServer::new("dash-text");
    let app = "in.example";
    let bad = "<script>alert(1)</script>\"'&";
    let shown = "&lt;script&gt;alert(1)&lt;/script&gt;&quot;&#39;&amp;";
    let mut list = test_list(app, &real.key, 2, &test_module(2), None);
    list.data = format!("data {bad}");
    list.important_at = 2;
    list.urgent_at = 2;
    list.made_for = list.short_name();
    let list_bytes = list.encode().unwrap();
    let list_name = sha256(&list_bytes);
    let signed_list = real.keys.signed(None, &list_bytes).unwrap();
    let signed_name = sha256(&signed_list);
    let slip = Slip {
        app: app.into(),
        number: 2,
        version: format!("$(x)`{bad}"),
        at: 1_800_000_000,
        by: format!("by {bad}"),
        after: Some(real.slip),
        lists: vec![Listed {
            list: list_name,
            went: Went::Air(signed_name),
        }],
        ..Default::default()
    };
    let signed_slip = real.keys.signed(None, slip.encode().as_bytes()).unwrap();
    {
        let owner = test_owner(&real.core);
        let module = test_module(2);
        owner
            .put(app, drip_server_core::Part::File(sha256(&module)), &module)
            .unwrap();
        owner
            .put(
                app,
                drip_server_core::Part::Paper(signed_name),
                &signed_list,
            )
            .unwrap();
        owner
            .release(
                app,
                test_seen(&real.core, app),
                &signed_slip,
                drip_server_core::Delivery::Default,
            )
            .unwrap();
    }
    real.slip = sha256(&signed_slip);
    let cookie = real.login();
    for path in [
        "",
        "/in.example",
        "/in.example/releases",
        "/in.example/changes",
    ] {
        let got = real.get(path, &cookie);
        assert_eq!(got.status, 200, "{path}: {}", got.body);
        got.lacks("<script");
        got.lacks("alert(1)</");
        got.lacks("--to $(x)");
    }
    let got = real.get("/in.example", &cookie);
    got.has(&format!("<bdi>data {shown}</bdi>"));
    got.has(&format!("<bdi>by {shown}</bdi> made it"));
    got.has(&format!("version <bdi>$(x)`{shown}</bdi>"));
    got.has("<strong>Urgent</strong>");
    // Every page keeps the same rules, also one that says no.
    for got in [
        real.get("", &cookie),
        real.get("/in.example", &cookie),
        real.get("/in.other", &cookie),
        real.get("/x", &cookie),
        real.get("", ""),
    ] {
        assert_eq!(
            got.header("Content-Security-Policy"),
            Some(
                "default-src 'none'; style-src 'self'; form-action 'self'; frame-ancestors 'none'; base-uri 'none'"
            )
        );
        assert_eq!(got.header("Cache-Control"), Some("no-store"));
        assert_eq!(got.header("X-Frame-Options"), Some("DENY"));
        assert_eq!(got.header("Content-Type"), Some("text/html; charset=utf-8"));
        for no in [" style=", " src=", "href=\"http", "url("] {
            got.lacks(no);
        }
    }
    let style = real.get("/style", "");
    assert_eq!(
        style.header("Content-Type"),
        Some("text/css; charset=utf-8")
    );
    assert!(!style.body.contains("url(") && !style.body.contains("@import"));
}

#[test]
fn dashboard_shows_release_pages_and_damage_without_hiding_others() {
    use drip_server_core::{Query, View};
    let mut real = DashServer::new("dash-peek");
    let app = "in.example";
    for number in 2..=52 {
        real.publish(number);
    }
    let cookie = real.login();
    let page = real.get(&format!("/{app}"), &cookie);
    assert_eq!(page.status, 200, "{}", page.body);
    page.has("All 52 releases");
    page.has("<h3>Release 52,");
    page.has("<h3>Release 43,");
    page.lacks("<h3>Release 42,");
    let all = real.get(&format!("/{app}/releases"), &cookie);
    assert_eq!(all.status, 200, "{}", all.body);
    all.has("<h3>Release 52,");
    all.has("<h3>Release 3,");
    all.lacks("<h3>Release 2,");
    all.has(&format!(
        "href=\"/ext/dashboard/{app}/releases/2\">Older ones</a>"
    ));
    let older = real.get(&format!("/{app}/releases/2"), &cookie);
    assert_eq!(older.status, 200, "{}", older.body);
    older.has("<h3>Release 2,");
    older.has("<h3>Release 1,");
    older.lacks("Older ones");
    assert_eq!(real.get(&format!("/{app}/releases/x"), &cookie).status, 404);

    // A missing or damaged list is shown in its card; other releases and apps stay.
    let paper = {
        let owner = test_owner(&real.core);
        let View::App { state, .. } = owner.state(Query::App(app)).unwrap() else {
            unreachable!()
        };
        state.slips[&52]
            .1
            .lists
            .iter()
            .find_map(|listed| match listed.went {
                drip_release::Went::Air(signed) => Some(signed),
                _ => None,
            })
            .unwrap()
    };
    std::fs::write(
        real.home.join(format!("store/apps/{app}/papers/{paper}")),
        b"x",
    )
    .unwrap();
    let damaged = real.get(&format!("/{app}"), &cookie);
    assert_eq!(damaged.status, 200, "{}", damaged.body);
    damaged.has("Its list is missing or damaged here");
    std::fs::create_dir_all(real.home.join("store/apps/in.broken/log")).unwrap();
    std::fs::write(real.home.join("store/apps/in.broken/log/1"), b"x").unwrap();
    let overview = real.get("", &cookie);
    assert_eq!(overview.status, 200, "{}", overview.body);
    overview.has("apps/in.broken/log/1 on the server is damaged");
    overview.has("in.example");
    overview.has("Last change:");
}

#[test]
fn back_to_app_lands_in_affected_channels_and_shows_in_dashboard() {
    use drip_engine::release::{List, sha256};
    use drip_release::{BackTo, Listed, Slip, Went};
    use drip_server_core::{Delivery, Part, Query, View};
    let mut real = DashServer::new("to-app-dash");
    let app = "in.example";
    real.publish(2);
    let room_before = match test_owner(&real.core).state(Query::App(app)).unwrap() {
        View::App { state, .. } => state.room,
        _ => unreachable!(),
    };
    let mut list = List {
        app: app.into(),
        number: 3,
        made_at: 1_800_000_000,
        key: real.key.clone(),
        files: vec![],
        to_app: true,
        data: "Back to app".into(),
        ..Default::default()
    };
    list.made_for = list.short_name();
    let list_bytes = list.encode().unwrap();
    let list_name = sha256(&list_bytes);
    let signed_list = real.keys.signed(None, &list_bytes).unwrap();
    let signed_name = sha256(&signed_list);
    let slip = Slip {
        app: app.into(),
        number: 3,
        version: "1.2".into(),
        at: 1_800_000_000,
        by: "Ann".into(),
        after: Some(real.slip),
        back_to: Some(BackTo::App),
        lists: vec![Listed {
            list: list_name,
            went: Went::Air(signed_name),
        }],
        ..Default::default()
    };
    let signed_slip = real.keys.signed(None, slip.encode().as_bytes()).unwrap();
    {
        let owner = test_owner(&real.core);
        owner
            .put(app, Part::Paper(signed_name), &signed_list)
            .unwrap();
        owner
            .release(
                app,
                test_seen(&real.core, app),
                &signed_slip,
                Delivery::Default,
            )
            .unwrap();
    }
    real.slip = sha256(&signed_slip);
    let state = match test_owner(&real.core).state(Query::App(app)).unwrap() {
        View::App { state, .. } => *state,
        _ => unreachable!(),
    };
    assert_eq!(state.channels["main"].at(), 3);
    assert_eq!(state.room, room_before);
    real.publish(4);
    let cookie = real.login();
    let page = real.get(&format!("/{app}"), &cookie);
    assert_eq!(page.status, 200, "{}", page.body);
    page.has("It went back to the release inside each app, without a download");
    page.has("made release 3, version 1.2, back to the app");
    page.has("drip rollback app.drip AndroidManifest.xml --to-app --send");
}

#[test]
fn bucket_meta_distinguishes_prefix_names() {
    let (temp, fake) = (Temp::new("prefix-meta"), Fake::new());
    let settings = settings(&fake, &temp, "prefix-meta");
    let bstore = store(&settings);
    let bytes = test_module(123);
    let hash = drip_engine::release::sha256(&bytes);
    let plain_path = format!("files/{hash}");
    let gz_path = format!("files/{hash}.gz");
    let plain_time = 1_750_000_000;
    let gz_time = 1_760_000_000;
    fake.clock.store(plain_time, Ordering::SeqCst);
    bstore.replace(&plain_path, &bytes).unwrap();
    fake.clock.store(gz_time, Ordering::SeqCst);
    bstore.replace(&gz_path, b"packed").unwrap();
    assert_eq!(
        bstore.meta(&plain_path).unwrap(),
        Some(drip_server_core::Meta {
            size: bytes.len() as u64,
            modified: plain_time,
        })
    );
    assert_eq!(
        bstore.meta(&gz_path).unwrap(),
        Some(drip_server_core::Meta {
            size: 6,
            modified: gz_time,
        })
    );
    bstore.remove(&plain_path).unwrap();
    assert_eq!(bstore.meta(&plain_path).unwrap(), None);
    assert_eq!(
        bstore.meta(&gz_path).unwrap(),
        Some(drip_server_core::Meta {
            size: 6,
            modified: gz_time,
        })
    );
}

#[allow(clippy::too_many_arguments)]
fn publish_custom(
    core: &Arc<Core>,
    keys: &drip_release::Keys,
    app: &str,
    key: &drip_server_core::Key,
    seen: u64,
    number: u64,
    module: &[u8],
    at: u64,
    after: Option<drip_engine::release::Name>,
    inside: bool,
) -> (u64, drip_engine::release::Name) {
    use drip_engine::release::{File, List, sha256};
    use drip_release::{Listed, Slip, Went};
    use drip_server_core::{Delivery, Part};
    let file = File {
        name: sha256(module),
        size: module.len() as u32,
    };
    let mut list = List {
        app: app.into(),
        number,
        made_at: at,
        key: key.clone(),
        files: vec![file],
        ..Default::default()
    };
    list.made_for = list.short_name();
    let list_bytes = list.encode().unwrap();
    let list_name = sha256(&list_bytes);
    let owner = test_owner(core);
    owner.put(app, Part::File(file.name), module).unwrap();
    let mut slip = Slip {
        app: app.into(),
        number,
        version: format!("1.{}", number - 1),
        at,
        by: "Ann".into(),
        after,
        ..Default::default()
    };
    if inside {
        let engine = b"engine\n".to_vec();
        let engine_name = sha256(&engine);
        owner.put(app, Part::Paper(list_name), &list_bytes).unwrap();
        owner.put(app, Part::Paper(engine_name), &engine).unwrap();
        slip.build = Some((1, list_name, engine_name));
        slip.lists.push(Listed {
            list: list_name,
            went: Went::Inside,
        });
    } else {
        let signed = keys.signed(None, &list_bytes).unwrap();
        let signed_name = sha256(&signed);
        owner.put(app, Part::Paper(signed_name), &signed).unwrap();
        slip.lists.push(Listed {
            list: list_name,
            went: Went::Air(signed_name),
        });
    }
    let signed_slip = keys.signed(None, slip.encode().as_bytes()).unwrap();
    let receipt = owner
        .release(app, seen, &signed_slip, Delivery::Default)
        .unwrap();
    (receipt.seen, sha256(&signed_slip))
}

#[test]
fn prune_on_bucket_handles_pagination_and_exact_sizes() {
    use drip_server_core::PruneOptions;
    use std::collections::BTreeMap;
    let (temp, fake) = (Temp::new("prune-bucket-pages"), Fake::new());
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let old_time = now - 60 * 86_400;
    fake.clock.store(old_time, Ordering::SeqCst);
    let settings = settings(&fake, &temp, "prune-pages");
    let core =
        Arc::new(Core::open_with_clock(settings.storage().unwrap(), move || old_time).unwrap());
    let (keys, key) = test_keys(&temp);
    let app = "in.example";
    let mut seen = test_owner(&core)
        .register(app, key.clone(), keys.second_public().unwrap())
        .unwrap()
        .seen;
    let mut hashes = BTreeMap::new();
    let mut after = None;
    for number in 1..=8 {
        let module = test_module(number);
        let (next, slip) = publish_custom(
            &core,
            &keys,
            app,
            &key,
            seen,
            number,
            &module,
            old_time,
            after,
            number == 1,
        );
        hashes.insert(number, drip_engine::release::sha256(&module));
        seen = next;
        after = Some(slip);
    }
    let options = PruneOptions {
        keep: 2,
        older_than: 30 * 86_400,
    };
    let plan = core.candidates(options).unwrap();
    assert_eq!(plan.kept_files, 3);
    assert_eq!(plan.remove.len(), 5);
    assert!(plan.remove_bytes() > 0);
    let done = core.prune(options).unwrap();
    assert_eq!(done.removed, 5);
    assert_eq!(done.freed_bytes, plan.remove_bytes());
    let bstore = store(&settings);
    for number in 2..=6 {
        assert!(
            bstore
                .read(&format!("files/{}", hashes[&number]), 4 << 20)
                .unwrap()
                .is_none()
        );
    }
    for number in [1, 7, 8] {
        assert!(
            bstore
                .read(&format!("files/{}", hashes[&number]), 4 << 20)
                .unwrap()
                .is_some()
        );
    }
}

#[test]
fn public_file_request_and_unauthenticated_api_never_touch_or_write() {
    use std::sync::atomic::AtomicU64;
    let (temp, fake) = (Temp::new("prune-auth"), Fake::new());
    let settings = settings(&fake, &temp, "prune-auth");
    let now = Arc::new(AtomicU64::new(NOW));
    let clock = now.clone();
    let core = Arc::new(
        Core::open_with_clock(settings.storage().unwrap(), move || {
            clock.load(Ordering::SeqCst)
        })
        .unwrap(),
    );
    let (keys, key) = test_keys(&temp);
    let app = "in.example";
    let seen = test_owner(&core)
        .register(app, key.clone(), keys.second_public().unwrap())
        .unwrap()
        .seen;
    let module = test_module(1);
    publish_custom(&core, &keys, app, &key, seen, 1, &module, NOW, None, true);
    let hash = drip_engine::release::sha256(&module);
    let setup = Setup::with_core(settings, core).unwrap();
    let running = setup
        .build(&[&logins])
        .unwrap()
        .start("127.0.0.1:0")
        .unwrap();
    let address = running.address;
    fake.asked.lock().unwrap().clear();
    let (status, body) = raw_http(address, "GET", &format!("/files/{hash}"), "", b"");
    assert_eq!(status, 200);
    assert_eq!(body, module);
    let (status, _) = raw_http(
        address,
        "POST",
        &format!("/v1/parts/{app}"),
        "Content-Type: application/json\r\n",
        br#"{"missing":[]}"#,
    );
    assert_eq!(status, 401);
    let (status, _) = raw_http(
        address,
        "PUT",
        &format!(
            "/v1/put/{app}/file/{}",
            drip_engine::release::sha256(b"stranger")
        ),
        "Content-Type: application/octet-stream\r\n",
        b"stranger",
    );
    assert_eq!(status, 401);
    let (status, _) = raw_http(
        address,
        "POST",
        &format!("/v1/release/{app}/1"),
        "Content-Type: application/octet-stream\r\n",
        b"x",
    );
    assert_eq!(status, 401);
    let asked = fake.asked.lock().unwrap();
    let writes: Vec<&String> = asked
        .iter()
        .filter(|req| req.starts_with("PUT ") || req.starts_with("DELETE "))
        .collect();
    assert!(
        writes.is_empty(),
        "stranger caused bucket writes: {writes:?}"
    );
}

#[test]
fn it_says_when_everybody_can_read_who_made_a_release() {
    let (temp, fake) = (Temp::new("public-history"), Fake::new());
    let settings = settings(&fake, &temp, "public-history");
    let core = Arc::new(Core::open(settings.storage().unwrap()).unwrap());
    let (keys, key) = test_keys(&temp);
    let app = "in.example";
    let seen = test_owner(&core)
        .register(app, key.clone(), keys.second_public().unwrap())
        .unwrap()
        .seen;
    publish_custom(
        &core,
        &keys,
        app,
        &key,
        seen,
        1,
        &test_module(1),
        NOW,
        None,
        true,
    );
    fake.public.store(true, Ordering::SeqCst);
    let err = Core::open(settings.storage().unwrap()).err().unwrap();
    assert!(
        err.to_string().contains("App histories must be private"),
        "{err}"
    );
    let err = crate::check::check(&settings.home).unwrap_err();
    assert!(
        err.contains("Warning: everybody can read `apps/` in the bucket"),
        "{err}"
    );
}

#[test]
fn a_bucket_that_is_away_changes_nothing_for_phones() {
    use drip_engine::release::{List, sha256};
    use drip_release::{Listed, Slip, Went};
    use drip_server_core::{Builder, Delivery, Part, Query, Trouble};
    use std::sync::atomic::AtomicBool;
    let (temp, fake) = (Temp::new("bucket-away"), Fake::new());
    let settings = settings(&fake, &temp, "bucket-away");
    let core = Arc::new(Core::open_with_clock(settings.storage().unwrap(), || NOW).unwrap());
    let (keys, key) = test_keys(&temp);
    let app = "in.example";
    let seen = test_owner(&core)
        .register(app, key.clone(), keys.second_public().unwrap())
        .unwrap()
        .seen;
    let (seen, build_slip) = publish_build(&core, &keys, app, &key, seen);
    let (seen, air_slip) = publish_air(
        &core,
        &keys,
        app,
        &key,
        seen,
        2,
        build_slip,
        None,
        Delivery::Default,
    );
    let module = test_module(3);
    let mut list = List {
        app: app.into(),
        number: 3,
        made_at: NOW,
        key: key.clone(),
        files: vec![drip_engine::release::File {
            name: sha256(&module),
            size: module.len() as u32,
        }],
        ..Default::default()
    };
    list.made_for = list.short_name();
    let short = list.short_name();
    let list_bytes = list.encode().unwrap();
    let list_name = sha256(&list_bytes);
    let signed_list = keys.signed(None, &list_bytes).unwrap();
    let signed_name = sha256(&signed_list);
    let slip = Slip {
        app: app.into(),
        number: 3,
        version: "1.2".into(),
        at: NOW,
        by: "Ann".into(),
        after: Some(air_slip),
        lists: vec![Listed {
            list: list_name,
            went: Went::Air(signed_name),
        }],
        ..Default::default()
    };
    let signed_slip = keys.signed(None, slip.encode().as_bytes()).unwrap();
    {
        let owner = test_owner(&core);
        owner
            .put(app, Part::File(sha256(&module)), &module)
            .unwrap();
        owner
            .put(app, Part::Paper(signed_name), &signed_list)
            .unwrap();
    }
    let gone = Arc::new(AtomicBool::new(false));
    let is_gone = gone.clone();
    *fake.plan.lock().unwrap() = Box::new(move |_, what| {
        if is_gone.load(Ordering::SeqCst) {
            return Act::Lost;
        }
        is_gone.store(
            what.starts_with("PUT ") && what.ends_with("/log/4"),
            Ordering::SeqCst,
        );
        Act::Good
    });
    let receipt = {
        let owner = test_owner(&core);
        owner
            .release(app, seen, &signed_slip, Delivery::Default)
            .unwrap()
    };
    assert!(receipt.late);
    let view = test_owner(&core).state(Query::App(app));
    match view {
        Err(Trouble::Disk(error)) => {
            assert!(!error.to_string().contains(SECRET));
        }
        other => panic!("expected an away bucket, got {other:?}"),
    }
    let running = Builder::new(core.clone()).start("127.0.0.1:0").unwrap();
    let list_path = format!("/{app}/main/{short}/0.list");
    let (status, body) = raw_http(running.address, "GET", &list_path, "", b"");
    assert_eq!(status, 500);
    assert!(!String::from_utf8_lossy(&body).contains(SECRET));
    *fake.plan.lock().unwrap() = Box::new(|_, _| Act::Good);
    core.repair(app).unwrap();
    let (status, body) = raw_http(running.address, "GET", &list_path, "", b"");
    assert_eq!(status, 200);
    assert_eq!(body, signed_list);
}

#[test]
fn counts_flush_from_two_servers_on_one_bucket() {
    let (temp, fake) = (Temp::new("counts-bucket"), Fake::new());
    let settings = settings(&fake, &temp, "counts-bucket");
    let store: Arc<dyn Store> = settings.storage().unwrap().into();
    let app = "in.example";
    let a = crate::counts::Counts::open(crate::Own::new(store.clone(), "counts").unwrap(), None)
        .unwrap();
    let b = crate::counts::Counts::open(crate::Own::new(store.clone(), "counts").unwrap(), None)
        .unwrap();
    let day = &drip_release::when(NOW)[..10];
    let body = format!(
        "drip counts 1\nmsg 0000000000000000\napp {app}\nrelease 1\nday {day}\nstarts 1\nbad 0\nbug_starts 0\ncrashes 0\n"
    );
    for counts in [&a, &b] {
        counts.take(app, body.as_bytes(), NOW, |_, _| true).unwrap();
        counts.flush().unwrap();
    }
    let paths = store.list_deep("own/counts/in.example", 1).unwrap();
    assert_eq!(paths.len(), 2);
    let report = a.report(app, NOW, crate::counts::oldest(NOW)).unwrap();
    let json = String::from_utf8(report.json(app, |_| true)).unwrap();
    assert!(json.contains("\"starts\":2"), "{json}");
}

#[test]
fn of_two_programs_with_one_bucket_each_change_counts() {
    use drip_server_core::{Command, Query, Trouble, View};
    use std::thread;
    let (temp, fake) = (Temp::new("two-programs"), Fake::new());
    let settings = settings(&fake, &temp, "two-programs");
    let app = "in.example";
    let core = Core::open(settings.storage().unwrap()).unwrap();
    let (keys, key) = test_keys(&temp);
    test_owner(&core)
        .register(app, key, keys.second_public().unwrap())
        .unwrap();
    let barrier = std::sync::Barrier::new(4);
    thread::scope(|scope| {
        for who in 0..4 {
            let settings = settings.clone();
            let barrier = &barrier;
            scope.spawn(move || {
                let core = Core::open(settings.storage().unwrap()).unwrap();
                let owner = core
                    .context("worker", &["*"], &["*"], &TEST_ACTIONS)
                    .unwrap();
                barrier.wait();
                for at in 0..4 {
                    let name = format!("c-{who}-{at}");
                    loop {
                        let seen = match owner.state(Query::App(app)).unwrap() {
                            View::App { seen, .. } => seen,
                            _ => unreachable!(),
                        };
                        match owner.change(app, seen, &name, Command::Create, "test") {
                            Ok(_) => break,
                            Err(Trouble::Changed(_)) => continue,
                            Err(why) => panic!("{why:?}"),
                        }
                    }
                }
            });
        }
    });
    let state = match test_owner(&core).state(Query::App(app)).unwrap() {
        View::App { state, .. } => *state,
        _ => unreachable!(),
    };
    assert_eq!(state.channels.len(), 17);
}

#[test]
fn late_crashes_trip_stop_bad_and_respect_per_id_limit() {
    use drip_server_core::{Action, Delivery, Folder, Rollout};
    use std::sync::atomic::AtomicU64;
    let temp = Temp::new("guard-late");
    let home = temp.0.join("home");
    crate::new(&home).unwrap();
    let now = Arc::new(AtomicU64::new(NOW));
    let clock = now.clone();
    let store_path = temp.0.join("store");
    let core = Arc::new(
        Core::open_with_clock(Box::new(Folder::new(&store_path).unwrap()), move || {
            clock.load(Ordering::SeqCst)
        })
        .unwrap(),
    );
    let (keys, key) = test_keys(&temp);
    let app = "in.example";
    let seen = test_owner(&core)
        .register(app, key.clone(), keys.second_public().unwrap())
        .unwrap()
        .seen;
    let (seen, build_slip) = publish_build(&core, &keys, app, &key, seen);
    publish_air(
        &core,
        &keys,
        app,
        &key,
        seen,
        2,
        build_slip,
        None,
        Delivery::With(Rollout::decode("10").unwrap()),
    );
    let mut settings = Settings::read(&home).unwrap();
    settings.store = store_path;
    settings.listen = "127.0.0.1:0".parse().unwrap();
    let setup = Setup::with_core(settings, core.clone()).unwrap();
    let live_counts = setup.counts_with(None).unwrap();
    let own = setup.own("stop_bad").unwrap();
    let job = core
        .context(
            "the counts",
            &["*"],
            &["*"],
            &[Action::State, Action::Stop, Action::Revert],
        )
        .unwrap();
    own.values(app, "main")
        .unwrap()
        .change(0, "ann", "test", "rule on\ntake_back false")
        .unwrap();
    take_counts(&live_counts, NOW, app, 1, 0..100, 10, 0);
    take_counts(&live_counts, NOW, app, 2, 0..100, 4, 0);
    let day = drip_release::when(NOW)[..10].to_string();
    let send_late = |phone_id: u64, seq: u64, late: u64| {
        let msg = (2u64 << 32) | (seq << 16) | phone_id;
        let body = format!(
            "drip counts 1\nmsg {msg:016x}\napp {app}\nrelease 2\nday {day}\nid {phone_id:032x}\nid_source random\nstarts 0\nbad 0\nbug_starts 0\ncrashes 0\nlate_crashes {late}\n"
        );
        live_counts
            .take(app, body.as_bytes(), NOW, |_, _| true)
            .map(|_| ())
    };
    let bad_without_start = format!(
        "drip counts 1\nmsg ffffffffffffffff\napp {app}\nrelease 2\nday {day}\nid {:032x}\nid_source random\nstarts 0\nbad 1\nbug_starts 0\ncrashes 1\n",
        1u64
    );
    assert_eq!(
        live_counts.take(app, bad_without_start.as_bytes(), NOW, |_, _| true),
        Err(400)
    );
    assert_eq!(send_late(0, 1, 36), Ok(()));
    assert_eq!(send_late(0, 2, 1), Err(429));
    now.store(NOW + 86_400, Ordering::SeqCst);
    crate::stop_bad::look(&job, &own, &live_counts, &Default::default());
    assert_eq!(
        test_channel(&core, app, "main")
            .going
            .as_ref()
            .map(|it| it.release),
        Some(2),
        "one phone must not stop a release"
    );
    for phone_id in 1..5 {
        assert_eq!(send_late(phone_id, 1, 5), Ok(()));
    }
    live_counts.flush().unwrap();
    crate::stop_bad::look(&job, &own, &live_counts, &Default::default());
    let channel = test_channel(&core, app, "main");
    assert!(channel.going.is_none());
    assert_eq!(channel.at(), 1);
    assert!(channel.stopped.contains(&2));
    let report = live_counts
        .report(app, NOW + 86_400, crate::counts::oldest(NOW + 86_400))
        .unwrap();
    let json = String::from_utf8(report.json(app, |_| true)).unwrap();
    assert!(json.contains("\"late_crashes\":56"), "{json}");
}

#[test]
fn a_guard_holds_while_a_plan_goes_on() {
    use drip_engine::release::Rule;
    use drip_server_core::{Action, Delivery, Folder, Rollout, Shares};
    use std::sync::atomic::AtomicU64;
    let temp = Temp::new("guard-plan");
    let home = temp.0.join("home");
    crate::new(&home).unwrap();
    let now = Arc::new(AtomicU64::new(NOW));
    let clock = now.clone();
    let store_path = temp.0.join("store");
    let core = Arc::new(
        Core::open_with_clock(Box::new(Folder::new(&store_path).unwrap()), move || {
            clock.load(Ordering::SeqCst)
        })
        .unwrap(),
    );
    let (keys, key) = test_keys(&temp);
    let app = "in.example";
    let seen = test_owner(&core)
        .register(app, key.clone(), keys.second_public().unwrap())
        .unwrap()
        .seen;
    let (seen, build_slip) = publish_build(&core, &keys, app, &key, seen);
    publish_air(
        &core,
        &keys,
        app,
        &key,
        seen,
        2,
        build_slip,
        None,
        Delivery::With(Rollout {
            shares: Shares::read("10, 100 after 1d").unwrap(),
            rule: Rule::all(),
            hours: None,
            at: None,
        }),
    );
    let mut settings = Settings::read(&home).unwrap();
    settings.store = store_path;
    settings.listen = "127.0.0.1:0".parse().unwrap();
    let setup = Setup::with_core(settings, core.clone()).unwrap();
    let live_counts = setup.counts_with(None).unwrap();
    let own = setup.own("stop_bad").unwrap();
    let job = core
        .context(
            "the counts",
            &["*"],
            &["*"],
            &[Action::State, Action::Stop, Action::Revert],
        )
        .unwrap();
    own.values(app, "main")
        .unwrap()
        .change(0, "ann", "test", "rule on\ntake_back false")
        .unwrap();
    take_counts(&live_counts, NOW, app, 2, 0..50, 4, 4);
    now.store(NOW + 3_600, Ordering::SeqCst);
    crate::stop_bad::look(&job, &own, &live_counts, &Default::default());
    now.store(NOW + 2 * 86_400, Ordering::SeqCst);
    run_plans(&core);
    let channel = test_channel(&core, app, "main");
    assert_eq!(channel.at(), 1);
    assert!(channel.going.is_none());
}
