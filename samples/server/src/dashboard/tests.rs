//! Dashboard tests over HTTP: login, pages, buttons, rights and safety.
use super::*;
use crate::Part;
use crate::tests::{
    NOW, Temp, api, counts_body, http, publish_air, publish_build, test_keys, test_list,
    test_module, test_owner, test_seen,
};
use crate::{
    Settings, counts, counts_with, dashboard, logins, plans, previews, stop_bad, switches,
};
use drip_server_core::Folder;
use std::path::PathBuf;
use std::sync::atomic::Ordering;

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

#[test]
fn one_request_reads_its_session_file_once() {
    use drip_server_core::{Meta, Store};
    struct Reads {
        inner: Folder,
        count: std::sync::atomic::AtomicUsize,
    }
    impl Store for Reads {
        fn read(&self, path: &str, limit: usize) -> std::io::Result<Option<Vec<u8>>> {
            self.count
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            self.inner.read(path, limit)
        }
        fn create(&self, path: &str, bytes: &[u8]) -> std::io::Result<bool> {
            self.inner.create(path, bytes)
        }
        fn replace(&self, path: &str, bytes: &[u8]) -> std::io::Result<()> {
            self.inner.replace(path, bytes)
        }
        fn remove(&self, path: &str) -> std::io::Result<()> {
            self.inner.remove(path)
        }
        fn list(&self, folder: &str) -> std::io::Result<Vec<String>> {
            self.inner.list(folder)
        }
        fn meta(&self, path: &str) -> std::io::Result<Option<Meta>> {
            self.inner.meta(path)
        }
        fn touch(&self, path: &str, bytes: &[u8]) -> std::io::Result<()> {
            self.inner.touch(path, bytes)
        }
        fn is_public(&self, path: &str) -> std::io::Result<bool> {
            self.inner.is_public(path)
        }
    }
    let temp = Temp::new("one-session-read");
    let home = temp.0.join("home");
    crate::new(&home).unwrap();
    let token = logins::make_login(&home, "owner", &[]).unwrap();
    let logins = Logins::open(&home).unwrap();
    let store = Arc::new(Reads {
        inner: Folder::new(&temp.0.join("store")).unwrap(),
        count: Default::default(),
    });
    let own = Own::new(store.clone(), "dashboard").unwrap();
    let secret = crate::random().unwrap();
    let (_, login_secret) = token.split_once(':').unwrap();
    let hash = sha256(login_secret.as_bytes());
    let text = format!("owner {hash} {}\n", NOW + 3600);
    own.create(
        &format!("sessions/{}", sha256(secret.as_bytes())),
        text.as_bytes(),
    )
    .unwrap();
    store.count.store(0, std::sync::atomic::Ordering::Relaxed);
    let (here, actor) = session_for(&own, &logins, false, NOW, &secret)
        .unwrap()
        .expect("session");
    assert_eq!(here.name, "owner");
    assert_eq!(actor.name, "owner");
    assert_eq!(store.count.load(std::sync::atomic::Ordering::Relaxed), 1);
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

fn spawn_outside_auth_backend(
    plan: impl Fn(&str) -> (u16, String) + Send + Sync + 'static,
) -> (std::net::SocketAddr, Arc<std::sync::atomic::AtomicUsize>) {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::AtomicUsize;

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let hits = Arc::new(AtomicUsize::new(0));
    let count = hits.clone();
    let plan = Arc::new(plan);
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let count = count.clone();
            let plan = plan.clone();
            std::thread::spawn(move || {
                let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(5)));
                let mut reader = BufReader::new(&stream);
                let mut line = String::new();
                if reader.read_line(&mut line).is_err() {
                    return;
                }
                let mut length = 0usize;
                loop {
                    let mut header = String::new();
                    if reader.read_line(&mut header).is_err() || header.trim().is_empty() {
                        break;
                    }
                    if let Some((name, value)) = header.trim_end().split_once(':')
                        && name.eq_ignore_ascii_case("content-length")
                    {
                        length = value.trim().parse().unwrap_or(0);
                    }
                }
                let mut body = vec![0u8; length];
                if reader.read_exact(&mut body).is_err() {
                    return;
                }
                count.fetch_add(1, Ordering::SeqCst);
                let token = match drip_server_core::Json::read(&body) {
                    Some(drip_server_core::Json::Object(map)) => match map.get("token") {
                        Some(drip_server_core::Json::Text(token)) => token.clone(),
                        _ => String::new(),
                    },
                    _ => String::new(),
                };
                let (status, reply) = plan(&token);
                let head = format!(
                    "HTTP/1.1 {status} x\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    reply.len()
                );
                let mut out = &stream;
                let _ = out.write_all(head.as_bytes());
                let _ = out.write_all(reply.as_bytes());
                let _ = out.flush();
            });
        }
    });
    (address, hits)
}

#[test]
fn the_dashboard_accepts_outside_logins_respects_their_rights_and_isolates_failures() {
    use std::sync::atomic::AtomicU64;

    let (backend_addr, hits) = spawn_outside_auth_backend(|token| match token {
        "eyJhbGciOiJIUzI1NiJ9.convex-admin-token" => (
            200,
            r#"{"name":"ann","apps":["in.example"],"channels":["*"],"may":["state","stop"]}"#
                .into(),
        ),
        "bad-json" => (200, "not json".into()),
        "down-error" => (500, "{}".into()),
        _ => (200, "{}".into()),
    });

    let temp = Temp::new("dash-outside-logins");
    let home = temp.0.join("home");
    crate::new(&home).unwrap();
    let local_login = crate::logins::make_login(&home, "owner", &[]).unwrap();
    let mut settings_text = std::fs::read_to_string(home.join("settings")).unwrap();
    settings_text.push_str(&format!("logins_at http://{backend_addr}/who\n"));
    std::fs::write(home.join("settings"), settings_text).unwrap();

    let clock = Arc::new(AtomicU64::new(NOW));
    let now = clock.clone();
    let store = temp.0.join("home/store");
    let core = Arc::new(
        Core::open_with_clock(Box::new(Folder::new(&store).unwrap()), move || {
            now.load(Ordering::SeqCst)
        })
        .unwrap(),
    );
    let (keys, key) = test_keys(&temp);
    let seen = test_owner(&core)
        .register("in.example", key.clone(), keys.second_public().unwrap())
        .unwrap()
        .seen;
    let (seen, slip) = publish_build(&core, &keys, "in.example", &key, seen);
    let _ = publish_air(
        &core,
        &keys,
        "in.example",
        &key,
        seen,
        2,
        slip,
        None,
        drip_server_core::Delivery::With(drip_server_core::Rollout::decode("50").unwrap()),
    );
    let other_seen = test_owner(&core)
        .register("in.other", key.clone(), keys.second_public().unwrap())
        .unwrap()
        .seen;
    let _ = publish_build(&core, &keys, "in.other", &key, other_seen);

    let mut settings = Settings::read(&home).unwrap();
    settings.listen = "127.0.0.1:0".parse().unwrap();
    let setup = Setup::with_core(settings, core.clone()).unwrap();
    // Install `&dashboard` before `&outside_logins` (same order as `main.rs`).
    let running = setup
        .build(&[&logins, &dashboard, &crate::outside_logins])
        .unwrap()
        .start("127.0.0.1:0")
        .unwrap();
    let address = running.address;

    // Outside token without `:` signs into the HTML dashboard.
    let outside_token = "eyJhbGciOiJIUzI1NiJ9.convex-admin-token";
    let login = dash_web(
        address,
        "POST /ext/dashboard/login",
        DASH_OWN,
        &dash_form(&[("to", ""), ("login", outside_token)]),
    );
    assert_eq!(
        (login.status, login.header("Location")),
        (303, Some("/ext/dashboard")),
        "{}",
        login.body
    );
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    let cookie = login.cookie();

    // The session file never writes the outside token or the cookie secret.
    let sessions_dir = store.join("own/dashboard/sessions");
    let entries: Vec<_> = std::fs::read_dir(&sessions_dir).unwrap().collect();
    assert_eq!(entries.len(), 1);
    let stored = std::fs::read_to_string(entries[0].as_ref().unwrap().path()).unwrap();
    assert!(!stored.contains(outside_token), "{stored}");

    // Dashboard shows only the allowed app and the marked `outside:ann` name.
    let overview = dash_web(address, "GET /ext/dashboard", &cookie, "");
    assert_eq!(overview.status, 200, "{}", overview.body);
    overview.has("outside:ann");
    overview.has("in.example");
    overview.lacks("in.other");

    // Disallowed app is refused.
    let forbidden_app = dash_web(address, "GET /ext/dashboard/in.other", &cookie, "");
    assert_eq!(forbidden_app.status, 403, "{}", forbidden_app.body);

    // Allowed app shows `Stop release 2` (`may: ["state", "stop"]`) but hides disallowed actions.
    let app_page = dash_web(address, "GET /ext/dashboard/in.example", &cookie, "");
    assert_eq!(app_page.status, 200, "{}", app_page.body);
    app_page.has("Stop release 2");
    app_page.lacks("Make a new channel");
    app_page.lacks("Change the share, rule or hours");

    // Direct POST for a disallowed action (`create` channel) is refused.
    let token = app_page.field("token");
    let seen = app_page.field("seen");
    let denied = dash_web(
        address,
        "POST /ext/dashboard/in.example/do",
        &format!("{DASH_OWN}{cookie}"),
        &dash_form(&[
            ("token", &token),
            ("seen", &seen),
            ("what", "channel"),
            ("channel", "beta"),
        ]),
    );
    assert_eq!(denied.status, 403, "{}", denied.body);

    // Allowed action (`stop`) succeeds and records `outside:ann`.
    let ask_stop = dash_web(
        address,
        "POST /ext/dashboard/in.example/ask",
        &format!("{DASH_OWN}{cookie}"),
        &dash_form(&[
            ("token", &token),
            ("seen", &seen),
            ("what", "stop"),
            ("channel", "main"),
        ]),
    );
    assert_eq!(ask_stop.status, 200, "{}", ask_stop.body);
    let do_stop = dash_web(
        address,
        "POST /ext/dashboard/in.example/do",
        &format!("{DASH_OWN}{cookie}"),
        &dash_form(&[
            ("token", &ask_stop.field("token")),
            ("seen", &ask_stop.field("seen")),
            ("what", "stop"),
            ("channel", "main"),
            ("reason", "dashboard stop"),
        ]),
    );
    assert_eq!(do_stop.status, 200, "{}", do_stop.body);
    do_stop.has("<bdi>outside:ann</bdi> stopped release 2");

    // API Bearer auth shares the same 30-second cache with dashboard login.
    let api_res = api(address, "GET", "/v1/state", outside_token, "", "");
    assert!(api_res.starts_with("HTTP/1.1 200 "), "{api_res}");
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    // Logging out ends the outside session.
    let out = dash_web(
        address,
        "POST /ext/dashboard/logout",
        &format!("{DASH_OWN}{cookie}"),
        &dash_form(&[("token", &token)]),
    );
    assert_eq!(out.status, 303);
    assert!(is_login_page(&dash_web(
        address,
        "GET /ext/dashboard",
        &cookie,
        ""
    )));

    // Rejected / malformed / 500 outside tokens fail cleanly with no cookie.
    for rejected in ["unknown-token", "bad-json", "down-error"] {
        let got = dash_web(
            address,
            "POST /ext/dashboard/login",
            DASH_OWN,
            &dash_form(&[("to", ""), ("login", rejected)]),
        );
        assert!(is_login_page(&got), "{rejected}: {}", got.body);
        assert!(got.header("Set-Cookie").is_none(), "{rejected}");
        got.has("This login isn&#39;t right");
    }

    // Local login still goes first and never calls the outside backend.
    let hits_before = hits.load(Ordering::SeqCst);
    let local_res = dash_web(
        address,
        "POST /ext/dashboard/login",
        DASH_OWN,
        &dash_form(&[("to", ""), ("login", &local_login)]),
    );
    assert_eq!(local_res.status, 303, "{}", local_res.body);
    assert_eq!(hits.load(Ordering::SeqCst), hits_before);
    let local_overview = dash_web(address, "GET /ext/dashboard", &local_res.cookie(), "");
    assert_eq!(local_overview.status, 200);
    local_overview.has("in.example");
    local_overview.has("in.other");

    running.stop();
}

#[test]
fn local_dashboard_login_still_works_when_outside_backend_is_down() {
    use std::sync::atomic::AtomicU64;

    // Bind and immediately drop a port so connecting fails immediately.
    let closed_port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();

    let temp = Temp::new("dash-outside-down");
    let home = temp.0.join("home");
    crate::new(&home).unwrap();
    let local_login = crate::logins::make_login(&home, "owner", &[]).unwrap();
    let mut settings_text = std::fs::read_to_string(home.join("settings")).unwrap();
    settings_text.push_str(&format!("logins_at http://{closed_port}/who\n"));
    std::fs::write(home.join("settings"), settings_text).unwrap();

    let clock = Arc::new(AtomicU64::new(NOW));
    let now = clock.clone();
    let store = temp.0.join("home/store");
    let core = Arc::new(
        Core::open_with_clock(Box::new(Folder::new(&store).unwrap()), move || {
            now.load(Ordering::SeqCst)
        })
        .unwrap(),
    );
    let mut settings = Settings::read(&home).unwrap();
    settings.listen = "127.0.0.1:0".parse().unwrap();
    let setup = Setup::with_core(settings, core).unwrap();
    let running = setup
        .build(&[&logins, &dashboard, &crate::outside_logins])
        .unwrap()
        .start("127.0.0.1:0")
        .unwrap();
    let address = running.address;

    // Outside token fails cleanly when the backend is unreachable.
    let bad = dash_web(
        address,
        "POST /ext/dashboard/login",
        DASH_OWN,
        &dash_form(&[("to", ""), ("login", "outside-token")]),
    );
    assert!(is_login_page(&bad), "{}", bad.body);
    assert!(bad.header("Set-Cookie").is_none());

    // Local login still works cleanly.
    let ok = dash_web(
        address,
        "POST /ext/dashboard/login",
        DASH_OWN,
        &dash_form(&[("to", ""), ("login", &local_login)]),
    );
    assert_eq!(ok.status, 303, "{}", ok.body);
    let page = dash_web(address, "GET /ext/dashboard", &ok.cookie(), "");
    assert_eq!(page.status, 200, "{}", page.body);
    page.has("<h1>All apps</h1>");

    running.stop();
}
