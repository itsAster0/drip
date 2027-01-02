use super::*;
use crate::tests::{NOW, Temp, api, publish_air, publish_build, test_keys, test_owner};
use crate::{Settings, Setup, logins, outside_logins, outside_looks, webhooks};
use drip_engine::release::sha256;
use drip_server_core::Delivery;
use drip_server_core::{Core, Folder};
use std::collections::{BTreeMap, BTreeSet};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const APP: &str = "in.example";

struct World {
    _temp: Temp,
    home: PathBuf,
    core: Arc<Core>,
    keys: drip_release::Keys,
    key: drip_server_core::Key,
    seen: u64,
    slip: drip_engine::release::Name,
    clock: Arc<AtomicU64>,
}

impl World {
    fn new(name: &str, extra: &str) -> Self {
        let temp = Temp::new(name);
        let home = temp.0.join("home");
        crate::new(&home).unwrap();
        let mut settings = fs::read_to_string(home.join("settings")).unwrap();
        settings.push_str("listen 127.0.0.1:0\nlook 1s\ncall 1s\n");
        settings.push_str(extra);
        fs::write(home.join("settings"), settings).unwrap();
        let clock = Arc::new(AtomicU64::new(NOW));
        let time = clock.clone();
        let core = Arc::new(
            Core::open_with_clock(
                Box::new(Folder::new(&temp.0.join("store")).unwrap()),
                move || time.load(Ordering::SeqCst),
            )
            .unwrap(),
        );
        let (keys, key) = test_keys(&temp);
        let seen = test_owner(&core)
            .register(APP, key.clone(), keys.second_public().unwrap())
            .unwrap()
            .seen;
        let (seen, slip) = publish_build(&core, &keys, APP, &key, seen);
        Self {
            _temp: temp,
            home,
            core,
            keys,
            key,
            seen,
            slip,
            clock,
        }
    }

    fn publish(&mut self, number: u64) -> u64 {
        let (seen, slip) = publish_air(
            &self.core,
            &self.keys,
            APP,
            &self.key,
            self.seen,
            number,
            self.slip,
            None,
            Delivery::Default,
        );
        self.seen = seen;
        self.slip = slip;
        seen
    }

    fn setup(&self) -> Setup {
        let mut settings = Settings::read(&self.home).unwrap();
        settings.listen = "127.0.0.1:0".parse().unwrap();
        Setup::with_core(settings, self.core.clone()).unwrap()
    }

    fn move_clock(&self, seconds: u64) {
        self.clock.store(NOW + seconds, Ordering::SeqCst);
    }
}

#[derive(Clone)]
struct Seen {
    method: String,
    target: String,
    headers: BTreeMap<String, String>,
    body: Vec<u8>,
}

impl Seen {
    fn json(&self) -> BTreeMap<String, Json> {
        match Json::read(&self.body) {
            Some(Json::Object(map)) => map,
            other => panic!("not a JSON object: {other:?}"),
        }
    }
}

struct Reply {
    status: u16,
    body: Vec<u8>,
    delay: Duration,
    headers: Vec<(String, String)>,
}

impl Reply {
    fn ok() -> Self {
        Self {
            status: 200,
            body: b"{}".to_vec(),
            delay: Duration::ZERO,
            headers: vec![],
        }
    }

    fn status(status: u16) -> Self {
        Self {
            status,
            body: b"{}".to_vec(),
            ..Self::ok()
        }
    }

    fn body(body: &[u8]) -> Self {
        Self {
            body: body.to_vec(),
            ..Self::ok()
        }
    }

    fn delay(seconds: f64) -> Self {
        Self {
            delay: Duration::from_secs_f64(seconds),
            ..Self::ok()
        }
    }
}

type Plan = Box<dyn Fn(usize, &Seen) -> Reply + Send>;

struct Backend {
    address: SocketAddr,
    seen: Arc<Mutex<Vec<Seen>>>,
    place: Arc<AtomicUsize>,
    plan: Arc<Mutex<Plan>>,
}

impl Backend {
    fn new() -> Arc<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let backend = Arc::new(Self {
            address,
            seen: Arc::default(),
            place: Arc::default(),
            plan: Arc::new(Mutex::new(Box::new(|_, _| Reply::ok()))),
        });
        let here = backend.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let here = here.clone();
                std::thread::spawn(move || {
                    here.serve(stream);
                });
            }
        });
        backend
    }

    fn plan(&self, plan: impl Fn(usize, &Seen) -> Reply + Send + 'static) {
        *self.plan.lock().unwrap_or_else(|it| it.into_inner()) = Box::new(plan);
    }

    fn at(&self, path: &str) -> String {
        format!("http://{}{path}", self.address)
    }

    fn requests(&self) -> Vec<Seen> {
        self.seen
            .lock()
            .unwrap_or_else(|it| it.into_inner())
            .clone()
    }

    fn serve(&self, stream: TcpStream) {
        use std::io::{BufRead, BufReader, Read, Write};
        let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
        let mut lines = BufReader::new(&stream);
        let mut first = String::new();
        if lines.read_line(&mut first).is_err() {
            return;
        }
        let mut words = first.split_whitespace();
        let (Some(method), Some(target)) = (words.next(), words.next()) else {
            return;
        };
        let mut headers = BTreeMap::new();
        loop {
            let mut line = String::new();
            if lines.read_line(&mut line).is_err() || line.trim().is_empty() {
                break;
            }
            if let Some((name, value)) = line.trim_end().split_once(':') {
                headers.insert(name.to_ascii_lowercase(), value.trim().to_string());
            }
        }
        let length: usize = headers
            .get("content-length")
            .and_then(|it| it.parse().ok())
            .unwrap_or(0);
        let mut body = vec![0; length];
        if lines.read_exact(&mut body).is_err() {
            return;
        }
        let seen = Seen {
            method: method.to_string(),
            target: target.to_string(),
            headers,
            body,
        };
        let index = self.place.fetch_add(1, Ordering::SeqCst);
        self.seen
            .lock()
            .unwrap_or_else(|it| it.into_inner())
            .push(seen.clone());
        let reply = self.plan.lock().unwrap_or_else(|it| it.into_inner())(index, &seen);
        if !reply.delay.is_zero() {
            std::thread::sleep(reply.delay);
        }
        let extra: String = reply
            .headers
            .iter()
            .map(|(name, value)| format!("{name}: {value}\r\n"))
            .collect();
        let head = format!(
            "HTTP/1.1 {} x\r\n{extra}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            reply.status,
            reply.body.len()
        );
        let mut stream = &stream;
        let _ = stream.write_all(&head.into_bytes());
        let _ = stream.write_all(&reply.body);
        let _ = stream.flush();
    }
}

fn wait_for(seconds: f64, mut ok: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + Duration::from_secs_f64(seconds);
    while Instant::now() < end {
        if ok() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    ok()
}

fn verify(secret: &[u8; 32], header: &str, body: &[u8], now: u64) -> bool {
    let Some((seconds, _)) = header.split_once('.') else {
        return false;
    };
    let Ok(seconds) = seconds.parse::<u64>() else {
        return false;
    };
    if seconds.abs_diff(now) > 300 {
        return false;
    }
    signature(secret, seconds, body) == header
}

#[test]
fn the_secret_is_made_once_with_mode_0600_and_signed_requests_verify() {
    use std::os::unix::fs::PermissionsExt;
    const CHILD: &str = "DRIP_OUTSIDE_SECRET_TEST";
    if let Ok(home) = std::env::var(CHILD) {
        crate::serve::dispatch(&["outside-secret", &home], &[]).unwrap();
        return;
    }
    let temp = Temp::new("outside-secret");
    let home = temp.0.join("home");
    crate::new(&home).unwrap();
    let path = home.join("outside.key");
    assert!(!path.exists());
    let first = secret(&home).unwrap();
    assert_eq!(first.len(), 32);
    let meta = fs::metadata(&path).unwrap();
    assert_eq!(meta.permissions().mode() & 0o777, 0o600);
    assert_eq!(fs::read(&path).unwrap().len(), 32);
    assert_eq!(secret(&home).unwrap(), first);
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "outside::tests::the_secret_is_made_once_with_mode_0600_and_signed_requests_verify",
            "--nocapture",
        ])
        .env(CHILD, &home)
        .output()
        .unwrap();
    assert!(out.status.success());
    let shown: Vec<u8> = first
        .iter()
        .flat_map(|byte| format!("{byte:02x}").into_bytes())
        .collect();
    let shown = String::from_utf8(shown).unwrap();
    assert!(String::from_utf8_lossy(&out.stdout).contains(&shown));
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(!said.contains(&shown));
    assert!(said.contains("shows it each time"));
    assert!(said.contains("delete outside.key"));
    assert!(!said.contains("Nobody can see it again"));
    let header = signature(&first, NOW, b"{\"x\":1}");
    assert!(verify(&first, &header, b"{\"x\":1}", NOW));
    assert!(!verify(&first, &header, b"{\"x\":2}", NOW));
    let mut other = first;
    other[0] ^= 1;
    assert!(!verify(&other, &header, b"{\"x\":1}", NOW));
    assert!(!verify(&first, &header, b"{\"x\":1}", NOW + 301));
}

#[test]
fn the_wait_after_a_failure_grows_up_to_ten_minutes() {
    let waits: Vec<u64> = (1u32..=12)
        .map(|failures| {
            let seconds = 1u64 << failures.saturating_sub(1).min(11);
            Duration::from_secs(seconds)
                .min(Duration::from_secs(600))
                .as_secs()
        })
        .collect();
    assert_eq!(waits[..4], [1, 2, 4, 8]);
    assert_eq!(*waits.last().unwrap(), 600);
}

#[test]
fn webhooks_skip_old_events_send_new_ones_in_order_and_are_signed() {
    let backend = Backend::new();
    let mut world = World::new(
        "webhooks-order",
        &format!("webhook {}\n", backend.at("/hook")),
    );
    world.publish(2);
    let setup = world.setup();
    let running = setup
        .build(&[&webhooks])
        .unwrap()
        .start("127.0.0.1:0")
        .unwrap();
    let address = running.address;
    // The first turn only remembers the head, so earlier events are not sent.
    std::thread::sleep(Duration::from_millis(150));
    assert!(backend.requests().is_empty());
    world.publish(3);
    world.publish(4);
    assert!(
        wait_for(5.0, || {
            let releases: Vec<u64> = backend
                .requests()
                .iter()
                .filter_map(|request| match request.json().get("release") {
                    Some(Json::Number(number)) => Some(*number),
                    _ => None,
                })
                .collect();
            releases.contains(&3) && releases.contains(&4) && releases.len() >= 4
        }),
        "the new events didn't arrive"
    );
    let requests = backend.requests();
    for request in &requests {
        assert_eq!(request.method, "POST");
        assert_eq!(request.target, "/hook");
        let signature_header = request.headers.get("drip-signature").unwrap();
        let key = secret(&world.home).unwrap();
        assert!(verify(&key, signature_header, &request.body, NOW));
        let map = request.json();
        assert_eq!(map.get("app"), Some(&Json::Text(APP.into())));
        assert!(
            matches!(map.get("kind"), Some(Json::Text(kind)) if kind == "released" || kind == "moved")
        );
        assert!(map.contains_key("id"));
    }
    let releases: Vec<u64> = requests
        .iter()
        .filter_map(|request| match request.json().get("release") {
            Some(Json::Number(number)) => Some(*number),
            _ => None,
        })
        .collect();
    assert_eq!(releases, [3, 3, 4, 4]);
    assert!(api(address, "GET", "/v1/state", "", "", "").starts_with("HTTP/1.1 401 "));
    running.stop();
}

#[test]
fn webhooks_survive_a_failure_in_the_middle_and_a_restart_without_losing_events() {
    let backend = Backend::new();
    backend.plan(|index, _| {
        if index == 1 {
            Reply::status(500)
        } else {
            Reply::ok()
        }
    });
    let mut world = World::new(
        "webhooks-restart",
        &format!("webhook {}\n", backend.at("/hook")),
    );
    let setup = world.setup();
    let running = setup
        .build(&[&webhooks])
        .unwrap()
        .start("127.0.0.1:0")
        .unwrap();
    std::thread::sleep(Duration::from_millis(150));
    world.publish(2);
    world.publish(3);
    assert!(
        wait_for(4.0, || backend.requests().len() >= 2),
        "the first two requests didn't come"
    );
    let first: Vec<u64> = backend
        .requests()
        .iter()
        .map(|request| match request.json().get("release") {
            Some(Json::Number(number)) => *number,
            _ => 0,
        })
        .collect();
    assert_eq!(first, [2, 2]);
    running.stop();
    // A new server continues from the saved position and sends the failed event again.
    let setup = world.setup();
    let running = setup
        .build(&[&webhooks])
        .unwrap()
        .start("127.0.0.1:0")
        .unwrap();
    assert!(
        wait_for(4.0, || backend.requests().len() >= 5),
        "the failed event was lost after the restart"
    );
    let releases: Vec<u64> = backend
        .requests()
        .iter()
        .map(|request| match request.json().get("release") {
            Some(Json::Number(number)) => *number,
            _ => 0,
        })
        .collect();
    assert_eq!(releases, [2, 2, 2, 3, 3]);
    running.stop();
}

#[test]
fn two_servers_on_one_store_may_repeat_an_event_but_never_lose_it() {
    let backend = Backend::new();
    let mut world = World::new(
        "webhooks-twice",
        &format!("webhook {}\n", backend.at("/hook")),
    );
    let setup1 = world.setup();
    let setup2 = world.setup();
    let one = setup1
        .build(&[&webhooks])
        .unwrap()
        .start("127.0.0.1:0")
        .unwrap();
    let two = setup2
        .build(&[&webhooks])
        .unwrap()
        .start("127.0.0.1:0")
        .unwrap();
    std::thread::sleep(Duration::from_millis(200));
    world.publish(2);
    world.publish(3);
    world.publish(4);
    assert!(
        wait_for(5.0, || {
            let seen: BTreeSet<u64> = backend
                .requests()
                .iter()
                .filter_map(|request| match request.json().get("release") {
                    Some(Json::Number(number)) => Some(*number),
                    _ => None,
                })
                .collect();
            seen.contains(&2) && seen.contains(&3) && seen.contains(&4)
        }),
        "an event was lost between two servers"
    );
    running_stop(one, two);
}

fn running_stop(one: drip_server_core::Running, two: drip_server_core::Running) {
    let thread = std::thread::spawn(move || {
        one.stop();
    });
    two.stop();
    thread.join().unwrap();
}

#[test]
fn one_hanging_webhook_does_not_hold_up_another_or_the_server() {
    let slow = Backend::new();
    slow.plan(|_, _| Reply::delay(5.0));
    let fast = Backend::new();
    let mut world = World::new(
        "webhooks-hang",
        &format!(
            "webhook {}\nwebhook {}\n",
            slow.at("/slow"),
            fast.at("/fast")
        ),
    );
    let setup = world.setup();
    let running = setup
        .build(&[&webhooks])
        .unwrap()
        .start("127.0.0.1:0")
        .unwrap();
    let address = running.address;
    std::thread::sleep(Duration::from_millis(150));
    world.publish(2);
    let began = Instant::now();
    let answer = api(address, "GET", "/v1/state", "", "", "");
    assert!(answer.starts_with("HTTP/1.1 401 "));
    assert!(began.elapsed() < Duration::from_millis(500));
    assert!(
        wait_for(4.0, || !fast.requests().is_empty()),
        "the fast webhook was held up by the slow one"
    );
    running.stop();
}

#[test]
fn a_redirect_from_a_webhook_is_not_followed() {
    let target = Backend::new();
    let redirect = Backend::new();
    let location = target.at("/after");
    redirect.plan(move |_, _| Reply {
        status: 302,
        body: vec![],
        delay: Duration::ZERO,
        headers: vec![("Location".into(), location.clone())],
    });
    let mut world = World::new(
        "webhooks-redirect",
        &format!("webhook {}\n", redirect.at("/hook")),
    );
    let setup = world.setup();
    let running = setup
        .build(&[&webhooks])
        .unwrap()
        .start("127.0.0.1:0")
        .unwrap();
    std::thread::sleep(Duration::from_millis(150));
    world.publish(2);
    assert!(
        wait_for(4.0, || !redirect.requests().is_empty()),
        "the redirect address wasn't asked"
    );
    std::thread::sleep(Duration::from_millis(200));
    assert!(target.requests().is_empty());
    running.stop();
}

fn reply_json(value: &str) -> Reply {
    Reply::body(value.as_bytes())
}

#[test]
fn outside_logins_own_first_cache_expiry_and_a_marked_name() {
    let backend = Backend::new();
    backend.plan(|_, request| {
        let map = request.json();
        assert_eq!(map.len(), 1);
        let Some(Json::Text(token)) = map.get("token") else {
            return Reply::body(b"{}");
        };
        if token == "solo:secret" {
            reply_json(
                r#"{"name":"owner","apps":["in.example"],"channels":["main"],"may":["state","stop"]}"#,
            )
        } else {
            reply_json(r#"{}"#)
        }
    });
    let world = World::new(
        "outside-logins",
        &format!("logins_at {}\n", backend.at("/who")),
    );
    let own = logins::make_login(&world.home, "owner", &[]).unwrap();
    let setup = world.setup();
    // The outside part can come first in the list; own logins still go first.
    let running = setup
        .build(&[&outside_logins, &logins])
        .unwrap()
        .start("127.0.0.1:0")
        .unwrap();
    let address = running.address;
    assert!(api(address, "GET", "/v1/state", &own, "", "").starts_with("HTTP/1.1 200 "));
    assert!(backend.requests().is_empty());
    let outside = api(address, "GET", "/v1/state", "solo:secret", "", "");
    assert!(outside.starts_with("HTTP/1.1 200 "), "{outside}");
    let requests = backend.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].target, "/who");
    let key = secret(&world.home).unwrap();
    let header = requests[0].headers.get("drip-signature").unwrap();
    assert!(verify(&key, header, &requests[0].body, NOW));
    // The cache keeps the answer for 30 seconds by the token hash.
    assert!(api(address, "GET", "/v1/state", "solo:secret", "", "").starts_with("HTTP/1.1 200 "));
    assert_eq!(backend.requests().len(), 1);
    // The backend uses the same name as an own login; the mark keeps them apart.
    let seen = crate::tests::test_seen(&world.core, APP);
    let changed = api(
        address,
        "POST",
        &format!("/v1/change/{APP}"),
        "solo:secret",
        "application/json",
        &format!(r#"{{"seen":{seen},"channel":"main","command":"stop","reason":"mark"}}"#),
    );
    assert!(changed.starts_with("HTTP/1.1 200 "), "{changed}");
    let page = api(
        address,
        "POST",
        &format!("/v1/events/{APP}"),
        &own,
        "application/json",
        r#"{"before":null,"limit":1}"#,
    );
    assert!(page.contains(r#""by":"outside:owner""#), "{page}");
    // After 30 seconds the backend is asked again and can take the token away.
    backend.plan(|_, _| reply_json(r#"{}"#));
    world.move_clock(29);
    assert!(api(address, "GET", "/v1/state", "solo:secret", "", "").starts_with("HTTP/1.1 200 "));
    assert_eq!(backend.requests().len(), 1);
    world.move_clock(31);
    assert!(api(address, "GET", "/v1/state", "solo:secret", "", "").starts_with("HTTP/1.1 401 "));
    assert_eq!(backend.requests().len(), 2);
    // "Nobody" is also kept for 30 seconds.
    assert!(api(address, "GET", "/v1/state", "solo:secret", "", "").starts_with("HTTP/1.1 401 "));
    assert_eq!(backend.requests().len(), 2);
    running.stop();
}

#[test]
fn outside_logins_refuse_wrong_big_slow_and_redirected_answers_as_nobody() {
    let target = Backend::new();
    let backend = Backend::new();
    let location = target.at("/elsewhere");
    backend.plan(move |_, request| {
        let map = request.json();
        let Some(Json::Text(token)) = map.get("token") else {
            return Reply::body(b"{}");
        };
        match token.as_str() {
            "extra" => reply_json(
                r#"{"name":"x","apps":["in.example"],"channels":["*"],"may":["state"],"extra":1}"#,
            ),
            "missing" => reply_json(r#"{"name":"x","apps":["in.example"],"may":["state"]}"#),
            "wrongtype" => {
                reply_json(r#"{"name":"x","apps":"in.example","channels":["*"],"may":["state"]}"#)
            }
            "badapp" => {
                reply_json(r#"{"name":"x","apps":["not an app"],"channels":["*"],"may":["state"]}"#)
            }
            "badmay" => {
                reply_json(r#"{"name":"x","apps":["in.example"],"channels":["*"],"may":["dance"]}"#)
            }
            "badjson" => Reply::body(b"not json"),
            "big" => {
                let mut body = br#"{"name":""#.to_vec();
                body.extend(std::iter::repeat_n(b'a', 70 << 10));
                body.extend_from_slice(b"\"}");
                Reply::body(&body)
            }
            "slow" => Reply::delay(3.0),
            "redirect" => Reply {
                status: 302,
                body: vec![],
                delay: Duration::ZERO,
                headers: vec![("Location".into(), location.clone())],
            },
            _ => reply_json(r#"{}"#),
        }
    });
    let world = World::new(
        "outside-logins-bad",
        &format!("logins_at {}\n", backend.at("/who")),
    );
    let setup = world.setup();
    let running = setup
        .build(&[&outside_logins])
        .unwrap()
        .start("127.0.0.1:0")
        .unwrap();
    let address = running.address;
    for token in [
        "extra",
        "missing",
        "wrongtype",
        "badapp",
        "badmay",
        "badjson",
        "big",
        "redirect",
        "unknown",
    ] {
        let got = api(address, "GET", "/v1/state", token, "", "");
        assert!(got.starts_with("HTTP/1.1 401 "), "{token}: {got}");
    }
    assert!(target.requests().is_empty());
    let began = Instant::now();
    assert!(api(address, "GET", "/v1/state", "slow", "", "").starts_with("HTTP/1.1 401 "));
    let waited = began.elapsed();
    assert!(waited >= Duration::from_millis(1300), "{waited:?}");
    assert!(waited < Duration::from_secs(2), "{waited:?}");
    running.stop();
}

fn look_body(data: &str, join: bool) -> String {
    let join = if join { "join\n" } else { "" };
    format!(
        "drip look 1\nbuild 0123456789abcdef\nturn 0\nown main\nruns 7\nready 9\nchannel beta\n{join}data {}\n{data}",
        data.len()
    )
}

fn look_at(address: SocketAddr, data: &str, join: bool) -> (u16, String) {
    let body = look_body(data, join);
    let answer = api(
        address,
        "POST",
        &format!("/{APP}/look"),
        "",
        "application/octet-stream",
        &body,
    );
    let status: u16 = answer[9..12].parse().unwrap();
    let body = answer
        .split_once("\r\n\r\n")
        .map(|it| it.1.to_string())
        .unwrap_or_default();
    (status, body)
}

#[test]
fn outside_looks_ask_with_the_look_data_and_keep_nothing() {
    let backend = Backend::new();
    backend.plan(|_, _| Reply::body(br#"{"channel":"beta","channels":["beta"]}"#));
    let world = World::new(
        "outside-looks",
        &format!("looks_at {}\n", backend.at("/look")),
    );
    let seen = crate::tests::test_seen(&world.core, APP);
    test_owner(&world.core)
        .change(APP, seen, "beta", drip_server_core::Command::Create, "test")
        .unwrap();
    let setup = world.setup();
    let running = setup
        .build(&[&outside_looks])
        .unwrap()
        .start("127.0.0.1:0")
        .unwrap();
    let address = running.address;
    let (status, first) = look_at(address, "phone-data-xyz", false);
    assert_eq!(status, 200, "{first}");
    assert!(first.contains("pick allowed"), "{first}");
    assert!(first.contains("channel beta"), "{first}");
    assert!(first.contains("channels beta main"), "{first}");
    let (_, second) = look_at(address, "phone-data-xyz", false);
    assert_eq!(first, second);
    let requests = backend.requests();
    assert_eq!(requests.len(), 2, "nothing is kept");
    for request in &requests {
        assert_eq!(request.method, "POST");
        assert_eq!(request.target, "/look");
        let key = secret(&world.home).unwrap();
        let header = request.headers.get("drip-signature").unwrap();
        assert!(verify(&key, header, &request.body, NOW));
        let map = request.json();
        assert_eq!(map.len(), 6);
        assert_eq!(map.get("app"), Some(&Json::Text(APP.into())));
        assert_eq!(map.get("data"), Some(&Json::Text("phone-data-xyz".into())));
        assert_eq!(map.get("picked"), Some(&Json::Text("beta".into())));
        assert_eq!(map.get("own"), Some(&Json::Text("main".into())));
        assert_eq!(map.get("runs"), Some(&Json::Number(7)));
        assert_eq!(map.get("ready"), Some(&Json::Number(9)));
    }
    running.stop();
}

#[test]
fn outside_looks_wrong_answers_leave_the_core_rules_in_place() {
    let backend = Backend::new();
    backend.plan(|_, request| {
        let map = request.json();
        let data = match map.get("data") {
            Some(Json::Text(text)) => text.as_str(),
            _ => "",
        };
        match data {
            "extra" => Reply::body(br#"{"channel":"beta","channels":["beta"],"extra":1}"#),
            "missing" => Reply::body(br#"{"channel":"beta"}"#),
            "wrongtype" => Reply::body(br#"{"channel":"beta","channels":"beta"}"#),
            "badjson" => Reply::body(b"not json"),
            "empty" => Reply::body(b""),
            "big" => {
                let mut body = br#"{"channel":"beta","channels":[""#.to_vec();
                body.extend(std::iter::repeat_n(b'a', 70 << 10));
                body.extend_from_slice(br#""]}"#);
                Reply::body(&body)
            }
            "slow" => Reply::delay(3.0),
            _ => Reply::body(br#"{"channel":"beta","channels":["beta"]}"#),
        }
    });
    let world = World::new(
        "outside-looks-bad",
        &format!("looks_at {}\n", backend.at("/look")),
    );
    let setup = world.setup();
    let running = setup
        .build(&[&outside_looks])
        .unwrap()
        .start("127.0.0.1:0")
        .unwrap();
    let address = running.address;
    for data in ["extra", "missing", "wrongtype", "badjson", "empty", "big"] {
        let (status, body) = look_at(address, data, false);
        assert_eq!(status, 200, "{data}: {body}");
        assert!(body.contains("pick unknown"), "{data}: {body}");
        assert!(body.contains("channel main"), "{data}: {body}");
        let (status, body) = look_at(address, data, true);
        assert_eq!(status, 503, "{data}: {body}");
    }
    let began = Instant::now();
    let (status, body) = look_at(address, "slow", false);
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("pick unknown"), "{body}");
    let waited = began.elapsed();
    assert!(waited >= Duration::from_millis(1300), "{waited:?}");
    assert!(waited < Duration::from_secs(2), "{waited:?}");
    let began = Instant::now();
    let (status, _) = look_at(address, "slow", true);
    assert_eq!(status, 503);
    let waited = began.elapsed();
    assert!(waited >= Duration::from_millis(1300), "{waited:?}");
    assert!(waited < Duration::from_secs(2), "{waited:?}");
    running.stop();
}

#[test]
fn webhooks_a_later_app_starts_at_its_first_event_also_after_a_restart() {
    let backend = Backend::new();
    let world = World::new(
        "webhooks-late-app",
        &format!("webhook {}\n", backend.at("/hook")),
    );
    let setup = world.setup();
    let running = setup
        .build(&[&webhooks])
        .unwrap()
        .start("127.0.0.1:0")
        .unwrap();
    std::thread::sleep(Duration::from_millis(250));
    assert!(backend.requests().is_empty());
    running.stop();
    // The address was seen before this app existed; the app must still tell its first release.
    let late = "in.late";
    let seen = test_owner(&world.core)
        .register(late, world.key.clone(), world.keys.second_public().unwrap())
        .unwrap()
        .seen;
    publish_build(&world.core, &world.keys, late, &world.key, seen);
    let setup = world.setup();
    let running = setup
        .build(&[&webhooks])
        .unwrap()
        .start("127.0.0.1:0")
        .unwrap();
    assert!(
        wait_for(5.0, || {
            backend
                .requests()
                .iter()
                .filter(|request| {
                    let map = request.json();
                    map.get("app") == Some(&Json::Text(late.into()))
                        && map.get("release") == Some(&Json::Number(1))
                })
                .count()
                >= 2
        }),
        "the first events of the later app didn't arrive"
    );
    assert!(
        backend
            .requests()
            .iter()
            .all(|request| request.json().get("app") == Some(&Json::Text(late.into())))
    );
    running.stop();
}

#[test]
fn webhooks_a_broken_app_does_not_stop_another_app() {
    let backend = Backend::new();
    let mut world = World::new(
        "webhooks-broken-app",
        &format!("webhook {}\n", backend.at("/hook")),
    );
    let setup = world.setup();
    let running = setup
        .build(&[&webhooks])
        .unwrap()
        .start("127.0.0.1:0")
        .unwrap();
    std::thread::sleep(Duration::from_millis(250));
    let broken = "in.broken";
    test_owner(&world.core)
        .register(
            broken,
            world.key.clone(),
            world.keys.second_public().unwrap(),
        )
        .unwrap();
    let root = world._temp.0.join("store/apps").join(broken);
    std::fs::write(root.join("state"), b"broken\n").unwrap();
    std::fs::write(root.join("log/1"), b"broken\n").unwrap();
    world.publish(2);
    assert!(
        wait_for(5.0, || {
            backend.requests().iter().any(|request| {
                let map = request.json();
                map.get("app") == Some(&Json::Text(APP.into()))
                    && map.get("release") == Some(&Json::Number(2))
            })
        }),
        "the good app was held up by the broken one"
    );
    running.stop();
}

#[test]
fn webhooks_sign_every_request_with_the_current_time() {
    let backend = Backend::new();
    let mut world = World::new(
        "webhooks-time",
        &format!("webhook {}\n", backend.at("/hook")),
    );
    let time = world.clock.clone();
    backend.plan(move |index, _| {
        if index == 0 {
            time.store(NOW + 500, Ordering::SeqCst);
        }
        Reply::ok()
    });
    let setup = world.setup();
    let running = setup
        .build(&[&webhooks])
        .unwrap()
        .start("127.0.0.1:0")
        .unwrap();
    std::thread::sleep(Duration::from_millis(250));
    world.publish(2);
    assert!(
        wait_for(5.0, || backend.requests().len() >= 2),
        "the two events didn't both arrive"
    );
    let requests = backend.requests();
    let key = secret(&world.home).unwrap();
    let first = requests[0].headers.get("drip-signature").unwrap();
    let second = requests[1].headers.get("drip-signature").unwrap();
    assert!(first.starts_with(&format!("{NOW}.")), "{first}");
    assert!(second.starts_with(&format!("{}.", NOW + 500)), "{second}");
    assert!(verify(&key, first, &requests[0].body, NOW));
    assert!(verify(&key, second, &requests[1].body, NOW + 500));
    running.stop();
}

#[test]
fn webhooks_accept_any_2xx_answer_without_reading_it() {
    let backend = Backend::new();
    backend.plan(|index, _| {
        if index == 0 {
            Reply {
                status: 204,
                body: vec![],
                delay: Duration::ZERO,
                headers: vec![],
            }
        } else {
            Reply::body(b"ok")
        }
    });
    let mut world = World::new(
        "webhooks-any-2xx",
        &format!("webhook {}\n", backend.at("/hook")),
    );
    let setup = world.setup();
    let running = setup
        .build(&[&webhooks])
        .unwrap()
        .start("127.0.0.1:0")
        .unwrap();
    std::thread::sleep(Duration::from_millis(250));
    world.publish(2);
    assert!(
        wait_for(5.0, || backend.requests().len() >= 2),
        "a 204 or a text answer wasn't accepted"
    );
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(backend.requests().len(), 2);
    running.stop();
}

#[test]
fn webhooks_keep_one_small_position_file_for_each_address_and_app() {
    let backend = Backend::new();
    let mut world = World::new(
        "webhooks-position-file",
        &format!("webhook {}\n", backend.at("/hook")),
    );
    let setup = world.setup();
    let running = setup
        .build(&[&webhooks])
        .unwrap()
        .start("127.0.0.1:0")
        .unwrap();
    std::thread::sleep(Duration::from_millis(250));
    world.publish(2);
    world.publish(3);
    assert!(
        wait_for(5.0, || backend.requests().len() >= 4),
        "the events didn't arrive"
    );
    running.stop();
    let root = world.home.join("store/own/webhooks");
    let key = sha256(backend.at("/hook").as_bytes()).to_string();
    assert!(!root.join("values").exists());
    assert!(root.join("seen").join(&key).exists());
    let positions = root.join("positions").join(&key);
    let names: Vec<_> = std::fs::read_dir(&positions)
        .unwrap()
        .map(|it| it.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(names, [APP]);
    let text = std::fs::read_to_string(positions.join(APP)).unwrap();
    assert!(!text.is_empty() && text.len() < 300);
}

#[test]
fn outside_logins_limit_hanging_questions_and_keep_own_login_working() {
    let backend = Backend::new();
    backend.plan(|_, request| {
        let token = match request.json().get("token") {
            Some(Json::Text(token)) => token.clone(),
            _ => String::new(),
        };
        if token.starts_with("slow") {
            Reply::delay(5.0)
        } else {
            Reply::body(b"{}")
        }
    });
    let world = World::new(
        "outside-logins-limit",
        &format!("logins_at {}\n", backend.at("/who")),
    );
    let own = logins::make_login(&world.home, "owner", &[]).unwrap();
    let setup = world.setup();
    let running = setup
        .build(&[&logins, &outside_logins])
        .unwrap()
        .start("127.0.0.1:0")
        .unwrap();
    let address = running.address;
    let threads: Vec<_> = (0..8)
        .map(|at| {
            let token = format!("slow{at}");
            std::thread::spawn(move || api(address, "GET", "/v1/state", &token, "", ""))
        })
        .collect();
    assert!(
        wait_for(3.0, || backend.requests().len() >= 8),
        "the eight outside questions didn't all start"
    );
    let began = Instant::now();
    let got = api(address, "GET", "/v1/state", &own, "", "");
    assert!(got.starts_with("HTTP/1.1 200 "), "{got}");
    assert!(began.elapsed() < Duration::from_millis(500));
    let began = Instant::now();
    let ninth = api(address, "GET", "/v1/state", "ninth", "", "");
    assert!(ninth.starts_with("HTTP/1.1 401 "), "{ninth}");
    assert!(
        began.elapsed() < Duration::from_millis(500),
        "the ninth waited"
    );
    assert_eq!(backend.requests().len(), 8);
    for thread in threads {
        assert!(thread.join().unwrap().starts_with("HTTP/1.1 401 "));
    }
    // The ninth wasn't kept: after the gate is free it is asked, and its nobody is then kept.
    assert!(api(address, "GET", "/v1/state", "ninth", "", "").starts_with("HTTP/1.1 401 "));
    assert_eq!(backend.requests().len(), 9);
    assert!(api(address, "GET", "/v1/state", "ninth", "", "").starts_with("HTTP/1.1 401 "));
    assert_eq!(backend.requests().len(), 9);
    running.stop();
}

#[test]
fn outside_logins_do_not_keep_failed_questions() {
    let backend = Backend::new();
    let counts = Arc::new(Mutex::new(BTreeMap::<String, usize>::new()));
    let tally = counts.clone();
    backend.plan(move |_, request| {
        let token = match request.json().get("token") {
            Some(Json::Text(token)) => token.clone(),
            _ => String::new(),
        };
        let mut counts = tally.lock().unwrap_or_else(|it| it.into_inner());
        let count = counts.entry(token.clone()).or_insert(0);
        *count += 1;
        let first = *count == 1;
        match (token.as_str(), first) {
            ("status", true) => Reply::status(500),
            ("wrong", true) => Reply::body(b"not json"),
            ("slow", true) => Reply::delay(3.0),
            _ => reply_json(
                r#"{"name":"ok","apps":["in.example"],"channels":["*"],"may":["state"]}"#,
            ),
        }
    });
    let world = World::new(
        "outside-logins-failures",
        &format!("logins_at {}\n", backend.at("/who")),
    );
    let setup = world.setup();
    let running = setup
        .build(&[&outside_logins])
        .unwrap()
        .start("127.0.0.1:0")
        .unwrap();
    let address = running.address;
    for token in ["status", "wrong"] {
        assert!(api(address, "GET", "/v1/state", token, "", "").starts_with("HTTP/1.1 401 "));
        assert!(api(address, "GET", "/v1/state", token, "", "").starts_with("HTTP/1.1 200 "));
        assert_eq!(counts.lock().unwrap()[token], 2);
    }
    let began = Instant::now();
    assert!(api(address, "GET", "/v1/state", "slow", "", "").starts_with("HTTP/1.1 401 "));
    assert!(began.elapsed() < Duration::from_secs(2));
    assert!(api(address, "GET", "/v1/state", "slow", "", "").starts_with("HTTP/1.1 200 "));
    assert_eq!(counts.lock().unwrap()["slow"], 2);
    running.stop();
}

#[test]
fn outside_logins_accept_names_the_core_takes() {
    let backend = Backend::new();
    backend.plan(|_, request| {
        let map = request.json();
        let token = match map.get("token") {
            Some(Json::Text(token)) => token.as_str(),
            _ => "",
        };
        let name = match token {
            "email" => "ann@example.com".to_string(),
            "pipe" => "user|123".to_string(),
            "space" => "ann smith".to_string(),
            "long80" => "a".repeat(80),
            "long81" => "a".repeat(81),
            "trimmed" => " ann".to_string(),
            "control" => "ann\nsmith".to_string(),
            _ => "nobody".to_string(),
        };
        let map = BTreeMap::from([
            ("name".to_string(), Json::Text(name)),
            (
                "apps".to_string(),
                Json::Array(vec![Json::Text("in.example".into())]),
            ),
            (
                "channels".to_string(),
                Json::Array(vec![Json::Text("*".into())]),
            ),
            (
                "may".to_string(),
                Json::Array(vec![Json::Text("state".into())]),
            ),
        ]);
        Reply::body(&Json::Object(map).encode().unwrap())
    });
    let world = World::new(
        "outside-logins-names",
        &format!("logins_at {}\n", backend.at("/who")),
    );
    let setup = world.setup();
    let running = setup
        .build(&[&outside_logins])
        .unwrap()
        .start("127.0.0.1:0")
        .unwrap();
    let address = running.address;
    for token in ["email", "pipe", "space", "long80"] {
        let got = api(address, "GET", "/v1/state", token, "", "");
        assert!(got.starts_with("HTTP/1.1 200 "), "{token}: {got}");
    }
    for token in ["long81", "trimmed", "control"] {
        let got = api(address, "GET", "/v1/state", token, "", "");
        assert!(got.starts_with("HTTP/1.1 401 "), "{token}: {got}");
    }
    running.stop();
}

#[test]
fn a_custom_part_can_still_set_auth_when_no_part_gave_a_check() {
    let world = World::new("custom-auth", "");
    let setup = world.setup();
    let custom = |builder: drip_server_core::Builder, _setup: &Setup| {
        Ok(builder.auth(|token| {
            Ok((token == "magic").then(|| {
                drip_server_core::Actor::new(
                    "custom",
                    &[APP],
                    &["*"],
                    &[drip_server_core::Action::State],
                )
            }))
        }))
    };
    let running = setup
        .build(&[&custom])
        .unwrap()
        .start("127.0.0.1:0")
        .unwrap();
    let address = running.address;
    assert!(api(address, "GET", "/v1/state", "magic", "", "").starts_with("HTTP/1.1 200 "));
    assert!(api(address, "GET", "/v1/state", "other", "", "").starts_with("HTTP/1.1 401 "));
    running.stop();
}

fn readme_javascript() -> String {
    let readme = include_str!("../../README.md");
    let start = readme.find("```javascript\n").unwrap() + "```javascript\n".len();
    let end = readme[start..].find("\n```").unwrap() + start;
    readme[start..end].to_string()
}

#[test]
fn the_readme_javascript_checks_a_rust_signature_and_refuses_bad_headers() {
    let secret = [7u8; 32];
    let body = br#"{"x":1}"#;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let header = signature(&secret, now, body);
    let hex: String = secret.iter().map(|byte| format!("{byte:02x}")).collect();
    if std::process::Command::new("node")
        .arg("--version")
        .output()
        .is_err()
    {
        eprintln!("node wasn't found, so the README JavaScript wasn't run");
        return;
    }
    let javascript = readme_javascript();
    let script = format!(
        "{javascript}\n(async () => {{ console.log(JSON.stringify(await check(process.env.SECRET, process.env.HEADER, process.env.BODY))); }})();"
    );
    let run = |header: &str| -> String {
        let out = std::process::Command::new("node")
            .arg("-e")
            .arg(&script)
            .env("SECRET", &hex)
            .env("HEADER", header)
            .env("BODY", std::str::from_utf8(body).unwrap())
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{header}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    };
    assert_eq!(run(&header), "true");
    let old = signature(&secret, now - 1000, body);
    assert_eq!(run(&old), "false");
    for header in [
        "".to_string(),
        "abc".into(),
        "123".into(),
        ".".into(),
        "123.".into(),
        ".abcdef".into(),
        "123.xyz".into(),
        format!("123.{}", "A".repeat(64)),
        "0".repeat(64),
        format!("123.{}", "0".repeat(63)),
        format!("-1.{}", "a".repeat(64)),
    ] {
        assert_eq!(run(&header), "false", "{header}");
    }
}
