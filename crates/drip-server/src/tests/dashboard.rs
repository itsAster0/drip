//! The dashboard as a browser sees it: over a real connection, with cookies and forms.

use super::*;
use crate::settings::Sessions;

/// What a browser says when a page of this server asks.
const OWN: &str = "Origin: https://releases.example.com\r\nSec-Fetch-Site: same-origin\r\n";

struct Got {
    status: u16,
    head: String,
    body: String,
}

impl Got {
    fn header(&self, name: &str) -> Option<&str> {
        let mut lines = self.head.lines();
        lines.find_map(|it| it.strip_prefix(name)?.strip_prefix(": "))
    }

    /// The cookie as a browser sends it back.
    fn cookie(&self) -> String {
        let set = self.header("Set-Cookie").unwrap();
        format!("Cookie: {}\r\n", set.split(';').next().unwrap())
    }

    /// The value of a hidden field, as text.
    fn field(&self, name: &str) -> String {
        let start = format!("name=\"{name}\" value=\"");
        let at = self.body.find(&start).expect(name) + start.len();
        let value = self.body[at..].split('"').next().unwrap();
        value
            .replace("&#39;", "'")
            .replace("&quot;", "\"")
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&amp;", "&")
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

fn form(fields: &[(&str, &str)]) -> String {
    let safe = |text: &str| -> String {
        let bytes = text.bytes();
        let one = bytes.map(|it| match it {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' => char::from(it).to_string(),
            b' ' => "+".into(),
            other => format!("%{other:02X}"),
        });
        one.collect()
    };
    let all = fields.iter().map(|it| format!("{}={}", it.0, safe(it.1)));
    all.collect::<Vec<_>>().join("&")
}

fn web(address: SocketAddr, what: &str, headers: &str, body: &str) -> Got {
    let mut stream = TcpStream::connect(address).unwrap();
    let wait = Some(Duration::from_secs(20));
    stream.set_read_timeout(wait).unwrap();
    let length = body.len();
    let head = format!("{what} HTTP/1.1\r\nHost: x\r\nContent-Length: {length}\r\n{headers}\r\n");
    stream.write_all((head + body).as_bytes()).unwrap();
    let mut all = String::new();
    stream.read_to_string(&mut all).unwrap();
    let (head, body) = all.split_once("\r\n\r\n").unwrap();
    Got {
        status: head[9..12].parse().unwrap(),
        head: head.into(),
        body: body.into(),
    }
}

impl Real {
    fn web(&self, what: &str, headers: &str, body: &str) -> Got {
        web(self.running.address, what, headers, body)
    }

    fn log_in(&self, login: &str, headers: &str) -> Got {
        let form = form(&[("to", ""), ("login", login)]);
        self.web("POST /dashboard/login", headers, &form)
    }

    /// The cookie of the owner.
    fn inside(&self) -> String {
        let got = self.log_in(&self.login, OWN);
        assert_eq!(
            (got.status, got.header("Location")),
            (303, Some("/dashboard"))
        );
        got.cookie()
    }

    fn look(&self, path: &str, cookie: &str) -> Got {
        self.web(&format!("GET /dashboard{path}"), cookie, "")
    }

    fn logins(&self) -> Logins {
        Logins::new(&self._temp.0.join("home"))
    }

    fn release(&self, number: u64) {
        let parcel = self.dev.release(&self.state(), number, number as i64);
        assert_eq!(self.send(&parcel), (200, String::new()));
    }
}

fn is_login(got: &Got) -> bool {
    got.status == 403 && got.body.contains("<h1>Log in</h1>")
}

#[test]
fn turned_off_it_gives_no_byte() {
    let real = real("dash-off", |it| it.dashboard = false);
    let nothing = real.web("GET /nothing", "", "");
    for path in [
        "",
        "/style",
        "/login",
        "/in.example",
        "/in.example/releases",
    ] {
        let got = real.look(path, "");
        assert_eq!(
            (got.head, got.body),
            (nothing.head.clone(), nothing.body.clone())
        );
    }
    let (got, nothing) = (
        real.log_in(&real.login, OWN),
        real.web("POST /nothing", OWN, ""),
    );
    assert_eq!((got.head, got.body), (nothing.head, nothing.body));
    assert!(!real._temp.0.join("home/store/sessions").exists());
}

#[test]
fn nobody_sees_anything_without_a_login() {
    let real = real("dash-login", |_| {});
    real.add();
    let all = ["", "/in.example", "/in.other", "/in.example/changes", "/x"];
    for cookie in ["", "Cookie: drip=x\r\n", "Cookie: a=b; __Host-drip=\r\n"] {
        for path in all {
            let got = real.look(path, cookie);
            assert!(is_login(&got), "{path}: {}", got.body);
            got.lacks("There is");
        }
    }
    // A link from another site comes without the cookie. Typing the address doesn't.
    for (site, says) in [
        ("cross-site", true),
        ("none", false),
        ("same-origin", false),
    ] {
        let got = real.look("/in.example", &format!("Sec-Fetch-Site: {site}\r\n"));
        let link = "<a href=\"/dashboard/in.example\">go on</a>";
        assert_eq!(got.body.contains(link), says, "{site}");
    }
    // Every wrong login hears the same, and none gets a cookie.
    let secret = real.login.split_once(':').unwrap().1;
    let wrong = real.log_in("owner:0", OWN);
    assert!(is_login(&wrong) && wrong.header("Set-Cookie").is_none());
    wrong.has("This login isn&#39;t right");
    for login in [format!("nobody:{secret}"), secret.into(), String::new()] {
        let got = real.log_in(&login, OWN);
        assert_eq!(
            (got.head, got.body),
            (wrong.head.clone(), wrong.body.clone())
        );
    }

    // The right one, also with the line break of a copy.
    let got = real.log_in(&format!("{}\n", real.login), OWN);
    assert_eq!(got.status, 303);
    let set = got.header("Set-Cookie").unwrap();
    let (first, rest) = set.split_once("; ").unwrap();
    assert_eq!(
        rest,
        "Path=/; HttpOnly; SameSite=Strict; Max-Age=604800; Secure"
    );
    let value = first.strip_prefix("__Host-drip=").unwrap();
    assert_eq!(value.len(), 64);
    assert_ne!(value, secret);
    assert_eq!(real.look("", &got.cookie()).status, 200);
    // Nothing that a request says takes `Secure` away. A page without HTTPS is told so, and gets nothing.
    for more in [
        "",
        "Origin: null\r\n",
        "X-Forwarded-Proto: http\r\n",
        "Origin: https://127.0.0.1\r\n",
    ] {
        let got = real.log_in(&real.login, more);
        assert!(
            got.header("Set-Cookie").unwrap().ends_with("; Secure"),
            "{more}"
        );
    }
    for origin in ["http://127.0.0.1:8087", "http://releases.example.com"] {
        let got = real.log_in(&real.login, &format!("Origin: {origin}\r\n"));
        assert_eq!((got.status, got.header("Set-Cookie")), (403, None));
        got.has("This page came without HTTPS");
    }
    // The cookie of a server without HTTPS isn't one here.
    assert!(is_login(
        &real.look("", &format!("Cookie: drip={value}\r\n"))
    ));
    // It goes to the app that somebody wanted to see, and never to another site.
    for (to, place) in [
        ("in.example", "/dashboard/in.example"),
        ("//evil.example", "/dashboard"),
        ("https://evil.example", "/dashboard"),
    ] {
        let form = form(&[("to", to), ("login", &real.login)]);
        let got = real.web("POST /dashboard/login", OWN, &form);
        assert_eq!(got.header("Location"), Some(place));
    }
    // Nothing secret was written down.
    let said = real.said.lock().unwrap().join("\n");
    assert!(said.contains("owner logged in to the dashboard"), "{said}");
    assert!(!said.contains(secret) && !said.contains(value), "{said}");
    let folder = real._temp.0.join("home/store/sessions");
    for entry in std::fs::read_dir(folder).unwrap() {
        let entry = entry.unwrap();
        let text = std::fs::read_to_string(entry.path()).unwrap();
        assert!(!text.contains(secret) && !text.contains(value));
        assert_ne!(entry.file_name().to_str().unwrap(), value);
        // Nobody gets one of these files from outside.
        let what = format!("GET /sessions/{}", entry.file_name().to_str().unwrap());
        assert_eq!(real.web(&what, "", "").status, 404);
    }
}

#[test]
fn a_session_ends() {
    let real = real("dash-ends", |_| {});
    let (first, second) = (real.inside(), real.inside());
    // The button ends this one, and no other.
    let token = real.look("", &first).field("token");
    let got = real.web(
        "POST /dashboard/logout",
        &format!("{OWN}{first}"),
        &form(&[("token", &token)]),
    );
    assert_eq!(got.status, 303);
    assert!(got.header("Set-Cookie").unwrap().contains("Max-Age=0"));
    assert!(is_login(&real.look("", &first)));
    assert_eq!(real.look("", &second).status, 200);
    // `drip-server logout` ends all of them, also when the same name gets another login.
    real.logins().remove("owner").unwrap();
    assert!(is_login(&real.look("", &second)));
    real.logins().add("owner").unwrap();
    assert!(is_login(&real.look("", &second)));

    // It ends when its time is over, and its file goes with the next login.
    let store = Folder::new(&real._temp.0.join("home/store")).unwrap();
    let logins = real.logins();
    let all = Sessions {
        store: &store,
        logins: &logins,
    };
    let lasts = Duration::from_secs(100);
    let secret = all.begin("owner", NOW, lasts).unwrap().unwrap();
    assert_eq!(all.whose(&secret, NOW + 99).unwrap(), Some("owner".into()));
    assert_eq!(all.whose(&secret, NOW + 100).unwrap(), None);
    // Half of a file, or a changed one, is no session, and goes too.
    let own = "0".repeat(64);
    let path = format!("sessions/{}", sha256(own.as_bytes()));
    for text in ["", "owner", "owner x 9\n", "owner 0 99999999999"] {
        store.replace(&path, text.as_bytes()).unwrap();
        assert_eq!(all.whose(&own, NOW).unwrap(), None);
    }
    let last = all.begin("owner", NOW + 100, lasts).unwrap().unwrap();
    let left = store.list("sessions").unwrap();
    assert!(left.contains(&sha256(last.as_bytes()).to_string()));
    assert!(!left.contains(&sha256(secret.as_bytes()).to_string()));
    assert!(!left.contains(&sha256(own.as_bytes()).to_string()));
    assert_eq!(all.begin("nobody", NOW, lasts).unwrap(), None);
}

/// As in a container: only the store is kept, the folder is made again at each start, and two programs run behind one address.
#[test]
fn a_session_needs_only_the_store() {
    let real = real("dash-container", |_| {});
    let line = std::fs::read_to_string(real._temp.0.join("home/logins")).unwrap();
    let program = |name: &str, logins: &str| {
        let home = real._temp.0.join(name);
        new(&home).unwrap();
        std::fs::write(home.join("logins"), logins).unwrap();
        let mut settings = Settings::read(&home).unwrap();
        settings.listen = SocketAddr::from(([127, 0, 0, 1], 0));
        settings.store = real._temp.0.join("home/store");
        settings.log = Log::Off;
        start(open(&settings).unwrap(), Logins::new(&home), settings).unwrap()
    };
    let (cookie, other) = (real.inside(), real.inside());
    let look = |at: &Running, cookie: &str| web(at.address, "GET /dashboard", cookie, "");
    let second = program("second", &line);
    assert_eq!(look(&second, &cookie).status, 200);
    // Logging out at one of them counts at the other.
    let token = look(&second, &cookie).field("token");
    let headers = format!("{OWN}{cookie}");
    let out = web(
        second.address,
        "POST /dashboard/logout",
        &headers,
        &form(&[("token", &token)]),
    );
    assert_eq!(out.status, 303);
    assert!(is_login(&real.look("", &cookie)));
    second.stop();
    // Without the login, or with another one of the same name, the next start knows the session no more.
    assert_eq!(look(&program("again", &line), &other).status, 200);
    assert!(is_login(&look(&program("without", ""), &other)));
    let changed = format!("owner {}\n", sha256(b"another"));
    assert!(is_login(&look(&program("changed", &changed), &other)));
}

#[test]
fn the_address_alone_leads_to_the_pages() {
    let on = real("dash-above", |it| it.https = false);
    let got = on.web("GET /", "", "");
    assert_eq!(
        (got.status, got.header("Location")),
        (303, Some("/dashboard"))
    );
    assert!(got.body.is_empty() && got.header("Set-Cookie").is_none());
    // Without HTTPS, on the machine itself.
    let got = on.log_in(&on.login, "Origin: http://127.0.0.1:8087\r\n");
    let set = got.header("Set-Cookie").unwrap();
    assert!(
        set.starts_with("drip=") && set.ends_with("; Max-Age=604800"),
        "{set}"
    );
    assert_eq!(on.look("", &got.cookie()).status, 200);
}

#[test]
fn a_foreign_page_can_do_nothing() {
    let real = real("dash-foreign", |_| {});
    let (cookie, other) = (real.inside(), real.inside());
    let token = real.look("", &cookie).field("token");
    let good = form(&[("token", &token)]);
    let post = |headers: &str, body: &str| {
        let what = "POST /dashboard/logout";
        real.web(what, &format!("{headers}{cookie}"), body).status
    };
    for site in ["cross-site", "same-site", "none", ""] {
        assert_eq!(
            post(&format!("Sec-Fetch-Site: {site}\r\n"), &good),
            403,
            "{site}"
        );
    }
    let foreign = real.look("", &other).field("token");
    let zeros = "0".repeat(64);
    for bad in ["", &token[..63], &foreign, &zeros] {
        assert_eq!(post(OWN, &form(&[("token", bad)])), 403);
    }
    for bad in ["", "a=b&a=b", "token", "token=%", "token=%zz", "token=%ff"] {
        assert_eq!(post(OWN, bad), 400, "{bad}");
    }
    assert_eq!(post(OWN, &form(&[("a", "b")])), 403);
    assert_eq!(post(OWN, &"a".repeat(9000)), 413);
    let put = format!("PUT /dashboard/logout HTTP/1.1\r\n{OWN}{cookie}\r\n");
    assert_eq!(real.raw(put.as_bytes()).0, 403);
    // Nobody can log others in from there either.
    let foreign = "Sec-Fetch-Site: cross-site\r\n";
    assert_eq!(real.log_in(&real.login, foreign).status, 403);
    assert!(
        real.log_in(&real.login, foreign)
            .header("Set-Cookie")
            .is_none()
    );
    // After all of that the session is still there. An older browser says nothing about the page, and the token is enough.
    assert_eq!(real.look("", &cookie).status, 200);
    assert_eq!(post("", &good), 303);
}

/// All come from the one address of what is in front. So nobody may be able to use up what the owner needs.
#[test]
fn wrong_logins_never_keep_the_owner_out() {
    let real = real("dash-tries", |_| {});
    let address = real.running.address;
    let ends = AtomicBool::new(false);
    let (waited, refused) = (AtomicUsize::new(0), AtomicUsize::new(0));
    thread::scope(|scope| {
        for _ in 0..3 * crate::dashboard::TRIES {
            scope.spawn(|| {
                while !ends.load(Ordering::SeqCst) {
                    let begin = Instant::now();
                    let form = form(&[("login", "owner:0")]);
                    let got = web(address, "POST /dashboard/login", OWN, &form);
                    if got.status == 503 {
                        got.has("Too many wrong logins");
                        refused.fetch_add(1, Ordering::SeqCst);
                        thread::sleep(Duration::from_millis(50));
                    } else {
                        assert!(is_login(&got) && begin.elapsed() >= Duration::from_secs(1));
                        waited.fetch_add(1, Ordering::SeqCst);
                    }
                }
            });
        }
        // From here on all places are taken.
        while refused.load(Ordering::SeqCst) == 0 {
            thread::sleep(Duration::from_millis(5));
        }
        let begin = Instant::now();
        let rounds = 10;
        (0..rounds).for_each(|_| drop(real.inside()));
        let took = begin.elapsed();
        ends.store(true, Ordering::SeqCst);
        // One that waited for its place would take a second each.
        assert!(took < Duration::from_secs(rounds / 2), "{took:?}");
    });
    assert!(waited.into_inner() >= crate::dashboard::TRIES);
}

/// What somebody wrote who has the key of an app, but shouldn't get more than that.
#[test]
fn the_text_of_a_release_stays_text() {
    let real = real("dash-text", |_| {});
    real.add();
    real.release(1);
    let bad = "<script>alert(1)</script>\"'&";
    let shown = "&lt;script&gt;alert(1)&lt;/script&gt;&quot;&#39;&amp;";
    let notes = |it: &mut List| {
        (it.important_at, it.urgent_at) = (2, 2);
        it.notes.insert("en".into(), format!("note {bad}"));
    };
    let slip = |it: &mut Slip| {
        it.by = format!("by {bad}");
        it.version = format!("$(x)`{bad}");
    };
    let parcel = real.dev.changed(&real.state(), 2, 2, notes, slip);
    assert_eq!(real.send(&parcel).0, 200);
    real.release(3);
    let cookie = real.inside();
    for path in [
        "",
        "/in.example",
        "/in.example/releases",
        "/in.example/changes",
    ] {
        let got = real.look(path, &cookie);
        assert_eq!(got.status, 200);
        got.lacks("<script");
        got.lacks("alert(1)</");
        got.lacks("--to $(x)");
    }
    let got = real.look("/in.example", &cookie);
    got.has(&format!("<bdi>note {shown}</bdi>"));
    got.has(&format!("<bdi>by {shown}</bdi> made it"));
    got.has(&format!("version <bdi>$(x)`{shown}</bdi>"));
    got.has("<strong>Urgent</strong>");
    // A plain version has its command.
    got.has("--to 1.0 --send");

    // Every page keeps the same rules, also one that says no.
    let text = |path: &str| real.look(path, &cookie);
    for got in [
        text(""),
        text("/in.example"),
        text("/in.other"),
        text("/x"),
        real.look("", ""),
    ] {
        let rules = got.header("Content-Security-Policy").unwrap();
        assert_eq!(
            rules,
            "default-src 'none'; style-src 'self'; form-action 'self'; frame-ancestors 'none'; base-uri 'none'"
        );
        assert_eq!(got.header("Cache-Control"), Some("no-store"));
        assert_eq!(got.header("X-Frame-Options"), Some("DENY"));
        assert_eq!(got.header("Content-Type"), Some("text/html; charset=utf-8"));
        for no in [" style=", " src=", "href=\"http", "url("] {
            got.lacks(no);
        }
    }
    let style = real.look("/style", "");
    assert_eq!(
        style.header("Content-Type"),
        Some("text/css; charset=utf-8")
    );
    assert!(!style.body.contains("url(") && !style.body.contains("@import"));
}

#[test]
fn the_pages_say_what_drip_channel_says() {
    let real = real("dash-pages", |_| {});
    let cookie = real.inside();
    real.look("", &cookie).has("No app is here yet");
    real.add();
    real.look("/in.example", &cookie)
        .has("This sends the first one");
    (1..=3).for_each(|it| real.release(it));
    let ask = |change: &str| {
        let change = Change::decode(&format!("{change}\n")).unwrap();
        let asked = shown_ask(real.book().count(), &change);
        let what = format!("POST /api/{APP}/changes");
        assert_eq!(real.text(&what, &real.owner(), asked.as_bytes()).0, 200);
    };
    ask("channel beta");
    ask("new main 10, 50 after 6h");
    real.release(4);
    let got = real.look("/in.example", &cookie);
    got.has("It has release 3, version 1.2 for all phones, and release 4, version 1.3 for 10% of them\n    50% 6h later, on ");
    got.has("The next step comes in 6 hours");
    got.has("New releases go to 10% of the phones of <code>main</code>, 50% after 6h");
    got.has("<p>Now for all phones of <code>beta</code>, and all phones of <code>main</code></p>");
    got.has("<p>Now for 10% of the phones of <code>main</code></p>");
    got.has("<bdi>owner</bdi> made the channel <code>beta</code>");
    got.has("<bdi>Ann</bdi> made release 4, version 1.3<br><span class=\"soft small\">just now");
    ask("stop main");
    let got = real.look("/in.example", &cookie);
    got.has("Stopped: release 4");
    got.has("<bdi>owner</bdi> stopped release 4, version 1.3 in <code>main</code>");
    real.look("", &cookie)
        .has("Last change: owner stopped release 4");

    // Older ones have pages of their own.
    (5..=60).for_each(|it| real.release(it));
    let got = real.look("/in.example", &cookie);
    got.has("All 60 releases");
    got.lacks("<h3>Release 50,");
    let got = real.look("/in.example/releases", &cookie);
    got.has("<h3>Release 11,");
    got.lacks("<h3>Release 10,");
    got.has("href=\"/dashboard/in.example/releases/10\"");
    let got = real.look("/in.example/releases/10", &cookie);
    got.has("<h3>Release 1,");
    got.lacks("Older ones");
    let got = real.look("/in.example/changes", &cookie);
    got.has("/changes/14\"");
    let got = real.look("/in.example/changes/14", &cookie);
    got.has("<bdi>owner</bdi> added the app");
    got.lacks("Older ones");
    for path in ["/in.other", "/x", "/in.example/x", "/in.example/releases/x"] {
        assert_eq!(real.look(path, &cookie).status, 404, "{path}");
    }

    // A list that is gone, and then an app that is damaged. The others are still shown.
    let slip = real.state().slips[&60].1.clone();
    let paper = Part::Paper(*slip.papers().first().unwrap());
    let store = real._temp.0.join("home/store");
    std::fs::write(store.join(paper.path(APP)), "x").unwrap();
    real.look("/in.example", &cookie)
        .has("Its list is missing or damaged here");
    std::fs::create_dir_all(store.join("apps/in.broken/log")).unwrap();
    std::fs::write(store.join("apps/in.broken/log/1"), "x").unwrap();
    let got = real.look("", &cookie);
    assert_eq!(got.status, 200);
    got.has("apps/in.broken/log/1 on the server is damaged");
    got.has("<code>beta</code> has release 3");
}

/// Somebody in front of the page of the app.
struct Person<'a> {
    real: &'a Real,
    cookie: String,
}

impl Person<'_> {
    fn page(&self) -> Got {
        self.real.look("/in.example", &self.cookie)
    }

    fn post(&self, path: &str, fields: &[(&str, &str)]) -> Got {
        let headers = format!("{OWN}{}", self.cookie);
        let what = format!("POST /dashboard/in.example{path}");
        self.real.web(&what, &headers, &form(fields))
    }

    /// Presses a button of this page. Only what the page has in its hidden fields goes along.
    fn asks(&self, page: &Got, fields: &[(&str, &str)]) -> Got {
        let (token, seen) = (page.field("token"), page.field("seen"));
        let all = [&[("token", &*token), ("seen", &*seen)], fields].concat();
        self.post("/ask", &all)
    }

    /// Says yes to what this page asks.
    fn yes(&self, page: &Got) -> Got {
        let all = ["token", "seen", "change"].map(|it| (it, page.field(it)));
        let all: Vec<(&str, &str)> = all.iter().map(|it| (it.0, &*it.1)).collect();
        self.post("/do", &all)
    }

    /// Both, with what the page in between has to say.
    #[track_caller]
    fn does(&self, fields: &[(&str, &str)], says: &[&str]) -> Got {
        let before = self.real.book().count();
        let ask = self.asks(&self.page(), fields);
        assert_eq!(ask.status, 200, "{}", ask.body);
        says.iter().for_each(|it| ask.has(it));
        assert_eq!(self.real.book().count(), before, "asking changed something");
        let done = self.yes(&ask);
        assert_eq!(done.status, 200, "{}", done.body);
        done.has("<h1>Done</h1>");
        assert_eq!(self.real.book().count(), before + 1);
        done
    }
}

#[test]
fn each_button_does_what_it_said() {
    let real = real("dash-buttons", |_| {});
    real.add();
    (1..=3).for_each(|it| real.release(it));
    let cookie = real.inside();
    let owner = Person {
        real: &real,
        cookie,
    };
    let main = |state: &State| state.channels["main"].clone();
    owner.does(
        &[("what", "channel"), ("channel", " beta ")],
        &[
            "<code>beta</code> is a new channel",
            "No phone gets anything else",
        ],
    );
    let done = owner.does(
        &[("what", "new"), ("channel", "beta"), ("share", "25")],
        &[
            "After this they go to 25% of the phones of <code>beta</code>",
            "25 get each new release at first",
        ],
    );
    done.has("<bdi>owner</bdi> let new releases go to 25% of the phones of <code>beta</code>");
    real.release(4);
    owner
        .page()
        .has("<option value=\"4\">release 4, version 1.3</option>");
    owner.does(
        &[("what", "give"), ("channel", "main"), ("release", "4"), ("share", "10, 40 after 6h, 100 after 1d")],
        &["Of 100 phones of <code>main</code>, about 10 get release 4, version 1.3, and the others get release 3, version 1.2"],
    );
    let state = real.state();
    assert_eq!(state.channels["beta"].going.as_ref().unwrap().share, 25);
    assert_eq!(main(&state).going.unwrap().then.len(), 2);

    // The next step comes now, and the one after it still waits.
    owner.page().has("Go on to 40% now");
    owner.does(
        &[("what", "next"), ("channel", "main")],
        &["about 40 get release 4"],
    );
    let going = main(&real.state()).going.unwrap();
    assert_eq!((going.share, going.then.len()), (40, 1));
    owner.does(
        &[("what", "share"), ("channel", "main"), ("share", "20")],
        &[
            "about 20 get release 4",
            "About 40 of 100 may have release 4 already, and keep it",
        ],
    );
    let done = owner.does(
        &[("what", "stop"), ("channel", "main")],
        &[
            "all 100 get release 3",
            "About 20 of 100 may have release 4 already, and keep it",
            "<code>drip rollback .. --send</code> repairs those",
        ],
    );
    done.has("<bdi>owner</bdi> stopped release 4, version 1.3 in <code>main</code>");
    assert_eq!(main(&real.state()).going, None);
    // It goes on again.
    owner.page().has("Go on with release 4");
    owner.does(
        &[
            ("what", "give"),
            ("channel", "main"),
            ("release", "4"),
            ("share", "50"),
        ],
        &[
            "Release 4 was stopped here before",
            "about 50 get release 4",
        ],
    );
    owner.page().has("Give it to all phones");
    owner.does(
        &[("what", "share"), ("channel", "main"), ("share", "100")],
        &["all 100 get release 4"],
    );
    assert_eq!(main(&real.state()).at(), 4);

    // What can't be done says why, and changes nothing.
    let (page, before) = (owner.page(), real.book().count());
    for (fields, status, why) in [
        (
            &[
                ("what", "give"),
                ("channel", "main"),
                ("release", "3"),
                ("share", "100"),
            ][..],
            422,
            "they take no older one",
        ),
        (
            &[("what", "share"), ("channel", "main"), ("share", "20")],
            422,
            "nothing to share out",
        ),
        (
            &[
                ("what", "share"),
                ("channel", "beta"),
                ("share", "50, 20 after 1h"),
            ],
            422,
            "higher than the one before",
        ),
        (
            &[("what", "share"), ("channel", "beta"), ("share", "<b>")],
            422,
            "<code>&lt;b&gt;</code> isn&#39;t a share",
        ),
        (&[("what", "next"), ("channel", "beta")], 422, "has no plan"),
        (
            &[("what", "stop"), ("channel", "../x")],
            422,
            "There is no channel",
        ),
        (
            &[("what", "channel"), ("channel", "<b>")],
            422,
            "can&#39;t be a channel",
        ),
        (
            &[("what", "channel"), ("channel", "a\nstop main")],
            422,
            "can&#39;t be a channel",
        ),
        (
            &[("what", "release"), ("channel", "main")],
            400,
            "isn&#39;t a request",
        ),
        (&[("what", "stop")], 400, "isn&#39;t a request"),
    ] {
        let got = owner.asks(&page, fields);
        assert_eq!(got.status, status, "{}", got.body);
        got.has(why);
    }
    // Nobody can ask for what only the program or a signature does.
    let (token, seen) = (page.field("token"), page.field("seen"));
    for (change, status) in [
        ("step main", 422),
        ("release 00", 400),
        ("app in.other", 400),
        ("", 400),
        ("stop main\n", 400),
    ] {
        let got = owner.post(
            "/do",
            &[("token", &token), ("seen", &seen), ("change", change)],
        );
        assert_eq!(got.status, status, "{change}: {}", got.body);
    }
    // The token counts for both steps, and without a login nothing happens.
    let ask = owner.asks(&page, &[("what", "stop"), ("channel", "main")]);
    for path in ["/ask", "/do"] {
        let fields = [
            ("seen", &*seen),
            ("what", "stop"),
            ("channel", "main"),
            ("change", "stop main"),
        ];
        assert_eq!(owner.post(path, &fields).status, 403);
        let all = [&[("token", &*token)], &fields[..]].concat();
        let headers = [
            OWN.to_string(),
            format!("Sec-Fetch-Site: cross-site\r\n{}", owner.cookie),
        ];
        for headers in headers {
            let what = format!("POST /dashboard/in.example{path}");
            assert_eq!(real.web(&what, &headers, &form(&all)).status, 403);
        }
    }
    real.logins().remove("owner").unwrap();
    assert!(is_login(&owner.yes(&ask)));
    assert_eq!(real.book().count(), before);
}

#[test]
fn of_two_people_the_second_hears_it() {
    let real = real("dash-two", |_| {});
    real.add();
    (1..=3).for_each(|it| real.release(it));
    let login = real.logins().add("ben").unwrap();
    let ben = real.log_in(&login, OWN).cookie();
    let owner = Person {
        real: &real,
        cookie: real.inside(),
    };
    let ben = Person {
        real: &real,
        cookie: ben,
    };
    let stop = [("what", "stop"), ("channel", "main")];
    let (page, both) = (
        ben.page(),
        [&owner, &ben].map(|it| it.asks(&it.page(), &stop)),
    );
    assert_eq!(owner.yes(&both[0]).status, 200);
    let count = real.book().count();
    // Ben meant release 3 too, and not the one before it.
    let why = "Meanwhile owner has changed something else. Nothing was done. Look again";
    for got in [ben.yes(&both[1]), ben.asks(&page, &stop)] {
        assert_eq!(got.status, 409);
        got.has("<h1>Somebody was faster</h1>");
        got.has(why);
    }
    // The owner pressed the button twice. That is no other person, and it's done once.
    let again = owner.yes(&both[0]);
    assert_eq!(again.status, 200);
    again.has("stopped release 3, version 1.2");
    assert_eq!(real.book().count(), count);
    assert!(
        real.said
            .lock()
            .unwrap()
            .iter()
            .any(|it| it.contains("stop main by owner"))
    );
}

/// The bucket goes away while somebody looks at the page.
#[test]
fn without_the_bucket_it_says_so() {
    use crate::s3::{Act, Fake, SECRET, bucket, is_real};
    if is_real() {
        return;
    }
    let fake = Fake::new();
    let real = real("dash-away", |settings| {
        let lines = bucket(&fake, &settings.home, "dash-away");
        std::fs::write(settings.home.join("settings"), lines).unwrap();
        settings.bucket = Settings::read(&settings.home).unwrap().bucket;
    });
    real.add();
    (1..=2).for_each(|it| real.release(it));
    let owner = Person {
        real: &real,
        cookie: real.inside(),
    };
    let page = owner.page();
    let stop = [("what", "stop"), ("channel", "main")];
    let ask = owner.asks(&page, &stop);
    let count = real.book().count();
    *fake.plan.lock().unwrap() = Box::new(|_, _| Act::Lost);
    for got in [
        owner.page(),
        real.look("", &owner.cookie),
        owner.asks(&page, &stop),
        owner.yes(&ask),
    ] {
        assert_eq!(got.status, 503);
        got.has("<h1>Not now</h1>");
        got.has("The server can&#39;t reach its bucket, so nothing can be changed now");
        got.lacks(SECRET);
    }
    // Sessions are there too, so nobody can log in either. When it's back, the same page still counts.
    assert_eq!(real.log_in(&real.login, OWN).status, 503);
    *fake.plan.lock().unwrap() = Box::new(|_, _| Act::Good);
    assert_eq!(owner.yes(&ask).status, 200);
    assert_eq!(real.book().count(), count + 1);
}

#[test]
fn rules_moments_hours_cancel_and_remind_in_dashboard() {
    use std::time::{SystemTime, UNIX_EPOCH};
    let real = real("dash-which", |_| {});
    real.add();
    (1..=2).for_each(|it| real.release(it));
    let owner = Person {
        real: &real,
        cookie: real.inside(),
    };

    // Create channel `beta` and route new releases there with a rule and step hours (with offset).
    owner.does(
        &[("what", "channel"), ("channel", "beta")],
        &["new channel"],
    );
    owner.does(
        &[
            ("what", "new"),
            ("channel", "beta"),
            ("share", "10, 50 after 6h, 100 after 1d"),
            ("rule", "android 12.., language hi en"),
            ("steps", "mon-fri 9-17 +05:30"),
        ],
        &[
            "10% of the phones of <code>beta</code> with Android 12 or later, language en or hi, 50% after 6h, 100% after 1d (steps mon-fri 9-17 +05:30)",
        ],
    );
    // The page holds the rule and step hours (including offset) in the "New releases" form!
    let page = owner.page();
    page.has("value=\"android 12.., language en hi\"");
    page.has("value=\"mon-fri 9-17 +05:30\"");
    page.has("(steps mon-fri 9-17 +05:30)");

    // Changing only the share (omitting rule/steps) keeps the rule and step hours intact.
    owner.does(
        &[("what", "new"), ("channel", "beta"), ("share", "20")],
        &[
            "20% of the phones of <code>beta</code> with Android 12 or later, language en or hi (steps mon-fri 9-17 +05:30)",
        ],
    );
    let st = real.state();
    assert_eq!(st.new_rule.to_string(), "android 12.., language en hi");
    assert_eq!(st.new_hours.unwrap().to_string(), "mon-fri 9-17 +05:30");

    // Clearing the rule and step hours explicitly names both on "Do it?".
    owner.does(
        &[
            ("what", "new"),
            ("channel", "beta"),
            ("share", "100"),
            ("rule", ""),
            ("steps", ""),
        ],
        &[
            "This removes the rule (<code>android 12.., language en hi</code>) from new releases",
            "This removes the step hours (<code>mon-fri 9-17 +05:30</code>) from new releases",
        ],
    );
    assert!(real.state().new_rule.is_empty());
    assert_eq!(real.state().new_hours, None);

    // Releases 3 and 4 land on `beta` (100% all), while `main` stays on release 2.
    real.release(3);
    real.release(4);

    // Give release 3 to `main` with a rule, plan and step hours.
    owner.does(
        &[
            ("what", "give"),
            ("channel", "main"),
            ("release", "3"),
            ("share", "10, 50 after 6h, 100 after 1d"),
            ("rule", "android 12.., maker 'acme corp'"),
            ("steps", "mon-fri 9-17"),
        ],
        &[
            "Android 12 or later, maker acme corp",
            "(steps mon-fri 9-17 UTC)",
        ],
    );
    let page = owner.page();
    page.has(
        "Now for 10% of the phones of <code>main</code> with Android 12 or later, maker acme corp",
    );
    page.has("Change the share, rule or hours");
    page.has("value=\"android 12.., maker &#39;acme corp&#39;\"");
    page.has("value=\"mon-fri 9-17 UTC\"");

    // "Go on to 50% now" preserves both the rule and step hours.
    owner.does(
        &[("what", "next"), ("channel", "main")],
        &["50% of phones with Android 12 or later, maker acme corp"],
    );
    let going = real.state().channels["main"].going.clone().unwrap();
    assert_eq!(going.share, 50);
    assert_eq!(going.rule.to_string(), "android 12.., maker 'acme corp'");
    assert_eq!(going.hours.unwrap().to_string(), "mon-fri 9-17 UTC");

    // Replacing `.next` (release 3) with release 4 (another rule) warns on "Do it?" about phones staying on release 2!
    let ask_replace = owner.asks(
        &owner.page(),
        &[
            ("what", "give"),
            ("channel", "main"),
            ("release", "4"),
            ("share", "100"),
            ("rule", "cpu arm64"),
        ],
    );
    assert_eq!(ask_replace.status, 200, "{}", ask_replace.body);
    ask_replace.has("Phones with Android 12 or later, maker acme corp that haven&#39;t looked yet won&#39;t get release 3, version 1.2 any more and stay on release 2, version 1.1");

    // Schedule release 4 for 2 days from now on `main` (while release 3 stays live in `.next`).
    let now_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let future_at = when(now_secs + 2 * 86_400);
    owner.does(
        &[
            ("what", "give"),
            ("channel", "main"),
            ("release", "4"),
            ("share", "100"),
            ("rule", "cpu arm64"),
            ("at", &future_at),
        ],
        &[
            "Nothing changes now.",
            "waiting: release 4, version 1.3 begins on",
        ],
    );
    let page = owner.page();
    page.has("Release 4 begins in");
    page.has("Take back release 4");
    page.has("Waiting for <code>main</code> on");

    // Asking to stop release 3 warns that waiting release 4 still begins and names `--cancel`!
    let ask_stop = owner.asks(&page, &[("what", "stop"), ("channel", "main")]);
    assert_eq!(ask_stop.status, 200, "{}", ask_stop.body);
    ask_stop.has("Release 4 still begins on");
    ask_stop.has("Use <code>--cancel</code> to take it back");

    // Take back release 4 with the "Take back" (`cancel`) button.
    owner.does(
        &[("what", "cancel"), ("channel", "main")],
        &[
            "Release 4 hadn&#39;t begun yet, so no phone has it",
            "No phone gets anything else because of this",
        ],
    );
    assert!(real.state().channels["main"].waiting.is_none());

    // "Give it to all phones" clears rule and step hours and promotes release 3 to `.list`.
    owner.does(
        &[
            ("what", "share"),
            ("channel", "main"),
            ("share", "100"),
            ("rule", ""),
            ("steps", ""),
        ],
        &[
            "This removes the rule (<code>android 12.., maker &#39;acme corp&#39;</code>)",
            "This removes the step hours (<code>mon-fri 9-17 UTC</code>)",
            "all 100 get release 3",
        ],
    );
    assert_eq!(real.state().channels["main"].at(), 3);
    assert!(real.state().channels["main"].going.is_none());

    // Remind setting: change to 14d, then off.
    owner.does(
        &[("what", "remind"), ("remind", "14d")],
        &[
            "Now phones outside a rule warn after 30d",
            "After this they warn after 14d",
            "No phone gets anything else",
        ],
    );
    assert_eq!(real.state().remind, Some(14 * 86_400));
    owner.page().has("Phones outside a rule warn after 14d");
    owner.does(
        &[("what", "remind"), ("remind", "off")],
        &["After this they warn never"],
    );
    assert_eq!(real.state().remind, None);
    owner.page().has("Phones outside a rule warn never");

    owner.does(
        &[
            ("what", "guard"),
            ("channel", "beta"),
            ("guard", "5% 3x from 1000"),
        ],
        &[
            "Now no release of <code>beta</code> stops by itself",
            "a release of <code>beta</code> stops by itself when 5 of 100 starts are bad, and 3 times as many as with the release before, from 1000 starts on",
        ],
    );
    owner.page().has("value=\"5% 3x from 1000\"");

    // Validation & XSS escaping: invalid rule, `<script>` in rule, bad steps/at/remind -> 422, no unescaped `<script>`.
    let (page, before) = (owner.page(), real.book().count());
    let past_at = when(now_secs - 3600);
    for (fields, why) in [
        (
            &[
                ("what", "give"),
                ("channel", "main"),
                ("release", "4"),
                ("share", "100"),
                ("rule", "<script>alert(1)</script>"),
            ][..],
            "&lt;script&gt;",
        ),
        (
            &[
                ("what", "give"),
                ("channel", "main"),
                ("release", "4"),
                ("share", "100"),
                ("steps", "not-hours"),
            ],
            "isn&#39;t a step window",
        ),
        (
            &[
                ("what", "give"),
                ("channel", "main"),
                ("release", "4"),
                ("share", "100"),
                ("at", &past_at),
            ],
            "passed already",
        ),
        (
            &[("what", "remind"), ("remind", "5m")],
            "<code>1d</code> to <code>365d</code>",
        ),
        (
            &[("what", "guard"), ("channel", "main"), ("guard", "2%")],
            "<code>2% 2x from 200</code>",
        ),
        (&[("what", "cancel"), ("channel", "main")], "no waiting"),
    ] {
        let got = owner.asks(&page, fields);
        assert_eq!(got.status, 422, "{}", got.body);
        got.has(why);
        got.lacks("<script>");
    }
    // `begin` cannot be triggered directly via `/do`.
    let (token, seen) = (page.field("token"), page.field("seen"));
    let bad_begin = owner.post(
        "/do",
        &[("token", &token), ("seen", &seen), ("change", "begin main")],
    );
    assert_eq!(bad_begin.status, 422);
    assert_eq!(real.book().count(), before);
}

#[test]
fn behind_warning_shows_in_dashboard_after_limit() {
    use std::time::{SystemTime, UNIX_EPOCH};
    let now_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let past = now_secs - 35 * 86_400;
    let temp = Temp::new("dash-behind");
    let home = temp.0.join("home");
    new(&home).unwrap();
    let logins = Logins::new(&home);
    let login = logins.add("owner").unwrap();
    let store_path = home.join("store");
    let dev = quick_dev("Ann");
    {
        let k = Keeper {
            store: Box::new(Folder::new(&store_path).unwrap()),
            now: Box::new(move || past),
            seen: Mutex::default(),
            verify: quick(),
            tell: Box::new(|_| {}),
        };
        k.add_app(APP, dev.key.clone(), dev.second.clone(), "owner")
            .unwrap();
        let p1 = dev.release(&state(&k), 1, 1);
        dev.send(&k, &p1).unwrap();
        let p2 = dev.release(&state(&k), 2, 2);
        for (part, bytes) in &p2.parts {
            k.put(APP, *part, bytes).unwrap();
        }
        k.take_with(
            APP,
            &p2.signed,
            Some(Rollout {
                shares: Shares::all(),
                rule: Rule::parse("android 12..").unwrap(),
                hours: None,
                at: None,
            }),
        )
        .unwrap();
    }
    let mut settings = Settings::read(&home).unwrap();
    settings.listen = SocketAddr::from(([127, 0, 0, 1], 0));
    settings.log = Log::Off;
    let running = start(open(&settings).unwrap(), logins, settings).unwrap();
    let logged = web(
        running.address,
        "POST /dashboard/login",
        OWN,
        &form(&[("to", ""), ("login", &login)]),
    );
    assert_eq!(logged.status, 303);
    let cookie = logged.cookie();
    let expected = "Warning: phones of <code>main</code> outside of the rule have had nothing new for 35 days (still on release 1, version 1.0)";
    let overview = web(running.address, "GET /dashboard", &cookie, "");
    assert_eq!(overview.status, 200);
    overview.has(expected);
    let app_page = web(
        running.address,
        &format!("GET /dashboard/{APP}"),
        &cookie,
        "",
    );
    assert_eq!(app_page.status, 200);
    app_page.has(expected);
    running.stop();
}

#[test]
fn any_bytes_are_a_form_or_none() {
    use crate::dashboard::fields;
    let text = [("a", "x y&=%+é"), ("b", "")];
    let good = fields(form(&text).as_bytes()).unwrap();
    assert_eq!(
        good,
        text.map(|it| (it.0.to_string(), it.1.to_string())).into()
    );
    let begin = form(&[
        ("token", "0a%"),
        ("share", "10, 50 after 6h"),
        ("channel", "é"),
    ]);
    for seed in 0..50_000 {
        let _ = fields(&drip_fuzz::damage(begin.as_bytes(), seed));
    }
}

#[test]
fn counts_need_a_cookie_and_show_places_bands_and_a_table() {
    let r = real("counts-page", |_| {});
    r.add();
    r.release(1);
    assert!(is_login(&r.look("/in.example/counts", "")));
    let cookie = r.inside();
    r.look("/in.example", &cookie)
        .has("/dashboard/in.example/counts");
    let post = |body: &str| r.ask("POST /in.example/counts", "", body.as_bytes()).0;
    let body = "drip counts 1\nmsg 0000000000000001\napp in.example\nrelease 1\nday 2020-01-01\nstarts 3\nbad 1\nbug_starts 1\ncrashes 0\nmem_warn 2\nmem_over 1\nmem_peak 64 2\nbug 1 Memory 3:7\n";
    assert_eq!(post(&body.replace("Memory", "<script>")), 400);
    assert_eq!(post(body), 200);
    let page = r.look("/in.example/counts", &cookie);
    for fragment in [
        "<table",
        "<svg",
        "2 of 3 starts over the warning, 1 stopped",
        "drip bug",
        "Memory 3:7",
    ] {
        page.has(fragment);
    }
    page.lacks("<script");
}

#[test]
fn counts_page_shows_per_release_phones_share_and_14_day_table() {
    let r = real("counts-per-release", |_| {});
    r.add();
    r.release(1);
    r.release(2);
    r.release(3);
    let cookie = r.inside();
    let post = |body: &str| {
        assert_eq!(r.ask("POST /in.example/counts", "", body.as_bytes()).0, 200);
    };

    // Today and yesterday in UTC (inside the 7-day window accepted by `counts::take`).
    let today_secs = clock();
    let today = when(today_secs)[..10].to_string();
    let yesterday = when(today_secs - 86_400)[..10].to_string();

    // Yesterday: 3 phones on release 1, 1 phone on release 2.
    for (msg, id, release) in [(1u64, 1u64, 1u64), (2, 2, 1), (3, 3, 1), (4, 4, 2)] {
        post(&format!(
            "drip counts 1\nmsg {msg:016x}\napp in.example\nrelease {release}\nday {yesterday}\nid {id:032x}\nid_source keystore\nstarts 1\nbad 0\nbug_starts 0\ncrashes 0\n"
        ));
    }
    // Today: 4 distinct reporting phones total:
    // - phones 1, 2, 3 on release 3 (75% today)
    // - phone 4 on release 2 (25% today)
    // - phone 3 ALSO ran release 2 earlier today before updating (so release 2 has 2 phones = 50% today!)
    for (msg, id, release) in [
        (10u64, 1u64, 3u64),
        (11, 2, 3),
        (12, 3, 3),
        (13, 3, 2),
        (14, 4, 2),
    ] {
        post(&format!(
            "drip counts 1\nmsg {msg:016x}\napp in.example\nrelease {release}\nday {today}\nid {id:032x}\nid_source keystore\nstarts 1\nbad 0\nbug_starts 0\ncrashes 0\n"
        ));
    }

    let page = r.look("/in.example/counts", &cookie);
    assert_eq!(page.status, 200);
    // CSP stays strict and unchanged, no scripts, no inline style attributes.
    assert_eq!(
        page.header("Content-Security-Policy"),
        Some(
            "default-src 'none'; style-src 'self'; form-action 'self'; frame-ancestors 'none'; base-uri 'none'"
        )
    );
    page.lacks("<script");
    page.lacks("style=");

    // Releases table shows per-release phones, today share, total, and inline bar SVG.
    for fragment in [
        "<th scope=\"col\">Phones</th>",
        "3 phones on the last day (75%, 3 in all)",
        "2 phones on the last day (50%, 2 in all)",
        "0 phones on the last day (3 in all)",
        "<svg class=\"bar\"",
        "width=\"75\"",
        "width=\"50\"",
        "Releases by day (last 14 days)",
        "A phone that updates during a day counts in both releases for that day.",
        "<svg class=\"stack\"",
        &format!("<th scope=\"row\">{today}</th><td>Release 3: 3 &middot; Release 2: 2</td>"),
        &format!("<th scope=\"row\">{yesterday}</th><td>Release 2: 1 &middot; Release 1: 3</td>"),
    ] {
        page.has(fragment);
    }

    // `GET /api/in.example/counts` (`drip counts`) also includes per-release phone lines.
    let (status, text) = r.text("GET /api/in.example/counts", &r.owner(), b"");
    assert_eq!(status, 200);
    assert!(
        text.contains("3 phones on the last day (75%, 3 in all)"),
        "{text}"
    );
    assert!(
        text.contains("2 phones on the last day (50%, 2 in all)"),
        "{text}"
    );
    assert!(
        text.contains("0 phones on the last day (3 in all)"),
        "{text}"
    );
}

#[test]
fn switches_confirm_escape_and_clear_old_names() {
    use drip_code::exports::{Constant, Export};
    let real = real("dash-switch", |_| {});
    real.add();
    let first = real.dev.changed(
        &real.state(),
        1,
        1,
        |list| {
            list.exports.push(Export {
                plugin: "switches".into(),
                name: "heading".into(),
                maker: "live".into(),
                value: Constant::Text("<script>default</script>".into()),
            })
        },
        |_| {},
    );
    assert_eq!(real.send(&first).0, 200);
    let owner = Person {
        real: &real,
        cookie: real.inside(),
    };
    let page = || real.look("/in.example/switches", &owner.cookie);
    owner.page().has("/dashboard/in.example/switches");
    let start = page();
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
    let ask = owner.asks(&start, &fields);
    ask.has("After this");
    ask.has("about 10 of 100");
    ask.has("Yes, do it");
    ask.lacks("<script>");
    ask.has("  &lt;script&gt;hello&lt;/script&gt;  ");
    let mut quoted = fields;
    quoted[2] = ("value", "keep `this` verbatim");
    owner.asks(&start, &quoted).has("keep `this` verbatim");
    quoted[2] = ("value", "bad");
    quoted[1] = ("switch", "<script>bad</script>");
    let bad = owner.asks(&start, &quoted);
    assert_eq!(bad.status, 422);
    bad.lacks("<script>");
    assert_eq!(owner.post("/ask", &fields).status, 403);
    assert!(real.state().switches.values.is_empty());
    assert_eq!(owner.yes(&ask).status, 200);
    let active = page();
    active.has("Go on to 50% now");
    active.has("mon-fri");
    owner.does(
        &[("what", "switch-next"), ("switch", "heading")],
        &["about 50 of 100"],
    );
    assert_eq!(owner.asks(&active, &fields).status, 409);
    owner.does(
        &[("what", "switch-all"), ("switch", "heading")],
        &["all 100 phones"],
    );
    let state = real.state();
    let plan = &state.switches.live("heading").unwrap().plan;
    assert!(plan.rule.is_empty() && plan.hours.is_none() && plan.shares == Shares::all());
    let at = drip_release::when(clock() + 3600);
    owner.does(
        &[
            ("what", "switch-set"),
            ("switch", "heading"),
            ("value", "New"),
            ("share", "100"),
            ("at", &at),
        ],
        &["waiting"],
    );
    owner.does(
        &[("what", "switch-cancel"), ("switch", "heading")],
        &["Only the waiting change"],
    );
    real.release(2);
    let old = page();
    old.has("The newest release has no switch");
    old.lacks("switch-set");
    assert_eq!(owner.asks(&old, &fields).status, 422);
    owner.does(
        &[("what", "switch-stop"), ("switch", "heading")],
        &["own default"],
    );
    assert!(real.state().switches.values.is_empty());
}

#[test]
fn back_to_app_lands_in_affected_channels_and_shows_in_dashboard() {
    let real = real("to-app-dash", |_| {});
    real.add();
    let cookie = real.inside();
    let owner = Person {
        real: &real,
        cookie: cookie.clone(),
    };
    real.release(1);
    real.release(2);
    // Add `beta` (starts at release 2) and put release 3 on `beta` only.
    owner.does(
        &[("what", "channel"), ("channel", "beta")],
        &["new channel"],
    );
    owner.does(
        &[("what", "new"), ("channel", "beta"), ("share", "10")],
        &["10%"],
    );
    real.release(3);

    // Send a `back to app` release (release 4) with zero module files.
    let to_app_parcel = |number: u64, st: &State| {
        let mut list = List {
            number,
            made_at: NOW,
            to_app: true,
            files: vec![],
            gone: BTreeSet::new(),
            ..can(&real.dev.key)
        };
        list.notes.insert("en".into(), "Back to app".into());
        let bytes = list.encode().unwrap();
        let name = sha256(&bytes);
        let signed = (real.dev.sign)(&bytes);
        let signed_name = sha256(&signed);
        let slip = Slip {
            app: APP.into(),
            number,
            version: format!("1.{}", number - 1),
            at: NOW,
            by: real.dev.name.into(),
            after: st.slips.last_key_value().map(|it| it.1.0),
            back_to: Some(BackTo::App),
            preview: None,
            refresh_of: None,
            lists: vec![Listed {
                list: name,
                went: Went::Air(signed_name),
            }],
            build: None,
            ways_back: vec![],
        };
        Parcel {
            parts: BTreeMap::from([(Part::Paper(signed_name), signed)]),
            signed: (real.dev.sign)(slip.encode().as_bytes()),
            list,
        }
    };

    let room_before = real.state().room;
    let p4 = to_app_parcel(4, &real.state());
    assert_eq!(real.send(&p4), (200, String::new()));
    let st = real.state();
    // Both `main` (had release 2) and `beta` (had release 3) get release 4 for all phones, 0 room added.
    assert_eq!(st.channels["main"].at(), 4);
    assert_eq!(st.channels["beta"].at(), 4);
    assert_eq!(st.channels["beta"].going, None);
    assert_eq!(st.room, room_before);

    // Release 5 goes to `beta` only; then release 6 (`back to app`) lands in `beta` ONLY (`main` is already back to app).
    real.release(5);
    let p6 = to_app_parcel(6, &real.state());
    assert_eq!(real.send(&p6), (200, String::new()));
    let st = real.state();
    assert_eq!(st.channels["main"].at(), 4);
    assert_eq!(st.channels["beta"].at(), 6);

    // Dashboard shows `back to app` in releases and changes, and `--to-app` command on older card.
    let app_page = real.look(&format!("/{APP}"), &cookie);
    assert_eq!(app_page.status, 200);
    app_page.has("It went back to the release inside each app, without a download");
    app_page.has("0 kB new");
    app_page.has("made release 6, version 1.5, back to the app");
    app_page.has("drip rollback app.drip AndroidManifest.xml --to-app --send");
}

#[test]
fn dashboard_shows_previews_apart_and_ends_or_extends_them() {
    let real = real("dash-preview", |s| s.https = false);
    real.add();
    real.release(1);

    // Send preview release 2 to `preview/login-fix` with 7d TTL.
    let p2 = real.dev.preview_release(&real.state(), 2, 2, "login-fix");
    assert_eq!(real.send_preview(&p2, 7 * 86_400), (200, String::new()));

    let cookie = real.inside();
    let app_page = real.look(&format!("/{APP}"), &cookie);
    assert_eq!(app_page.status, 200);
    // Previews section is separate from Channels.
    let channels_at = app_page.body.find("<h2>Channels</h2>").unwrap();
    let previews_at = app_page.body.find("<h2>Previews</h2>").unwrap();
    let releases_at = app_page.body.find("<h2>Releases</h2>").unwrap();
    assert!(channels_at < previews_at && previews_at < releases_at);
    let channels_html = &app_page.body[channels_at..previews_at];
    let previews_html = &app_page.body[previews_at..releases_at];
    assert!(
        !channels_html.contains("preview/login-fix"),
        "{channels_html}"
    );
    assert!(
        previews_html.contains("preview/login-fix"),
        "{previews_html}"
    );
    assert!(previews_html.contains("Ends "), "{previews_html}");
    assert!(previews_html.contains("End now"), "{previews_html}");
    assert!(
        previews_html.contains("Give it more time"),
        "{previews_html}"
    );
    // Regular channel "Give it another release" must not offer the preview release.
    assert!(!channels_html.contains("value=\"2\""), "{channels_html}");
    // Preview release card has no "Go back to it" command.
    let releases_html = &app_page.body[releases_at..];
    assert!(
        releases_html.contains("Preview for <code>preview/login-fix</code>"),
        "{releases_html}"
    );
    assert!(!releases_html.contains("--to 1.1"), "{releases_html}");

    let headers = format!("{OWN}{cookie}");
    let token = app_page.field("token");

    // Extend preview via dashboard (ask -> confirm -> do -> logged).
    let seen = real.book().count().to_string();
    let ask_extend = form(&[
        ("token", &token),
        ("seen", &seen),
        ("what", "preview"),
        ("channel", "preview/login-fix"),
        ("ttl", "30d"),
    ]);
    let confirm = real.web(&format!("POST /dashboard/{APP}/ask"), &headers, &ask_extend);
    assert_eq!(confirm.status, 200, "{}", confirm.body);
    confirm.has("Yes, do it");
    let encoded_change = confirm.field("change");
    let do_extend = form(&[
        ("token", &token),
        ("seen", &seen),
        ("change", &encoded_change),
    ]);
    let done = real.web(&format!("POST /dashboard/{APP}/do"), &headers, &do_extend);
    assert_eq!(done.status, 200, "{}", done.body);
    done.has("extended preview");
    let new_end = real.state().channels["preview/login-fix"]
        .expires_at
        .unwrap();
    assert!(new_end >= clock() + 29 * 86_400);

    // End preview early via dashboard (ask -> confirm -> do -> logged).
    let seen = real.book().count().to_string();
    let ask_end = form(&[
        ("token", &token),
        ("seen", &seen),
        ("what", "expire"),
        ("channel", "preview/login-fix"),
    ]);
    let confirm = real.web(&format!("POST /dashboard/{APP}/ask"), &headers, &ask_end);
    assert_eq!(confirm.status, 200, "{}", confirm.body);
    confirm.has("Yes, do it");
    let encoded_change = confirm.field("change");
    let do_end = form(&[
        ("token", &token),
        ("seen", &seen),
        ("change", &encoded_change),
    ]);
    let done = real.web(&format!("POST /dashboard/{APP}/do"), &headers, &do_end);
    assert_eq!(done.status, 200, "{}", done.body);
    done.has("ended preview");
    assert!(!real.state().channels.contains_key("preview/login-fix"));
    assert!(real.state().expired_previews.contains("preview/login-fix"));
}
