//! The pages for a browser: plain HTML without a script. Whatever comes from outside goes through [`Page::text`], and HTML itself can only
//! be written down in this file. `docs/server.md` says what each page is for and how one logs in.

use std::collections::BTreeMap;
use std::fmt::{self, Display, Write};
use std::thread;
use std::time::Duration;

use drip_engine::release::{List, Name, sha256};
use drip_release::{Slip, Went, when};

use crate::http::{Answer, Connection, Head};
use crate::keeper::Part;
use crate::settings::same;
use crate::state::{Book, Change, Channel, State, is_app};
use crate::store::is_plain;
use crate::words::{ago, has, new_ones, room, stopped, told};
use crate::{Log, Server, Stop};

/// The first name in the path of each page. No app can have it, because the id of an app has a point.
pub const PATH: &str = "dashboard";
/// How many logins are tried at once, and how long a wrong one keeps its place.
pub const TRIES: usize = 4;
const WRONG: Duration = Duration::from_secs(1);
/// The most bytes of a form.
const MAX_FORM: usize = 8 << 10;
/// So many releases or changes are on the page of an app, and on a page of their own.
const FEW: usize = 10;
const MANY: usize = 50;

const STYLE: &str = include_str!("dashboard.css");
/// A page may have the style from here, and send its forms here. Nothing else: no script, no picture, no other page around it.
const RULES: &str = "Content-Security-Policy: default-src 'none'; style-src 'self'; form-action 'self'; frame-ancestors 'none'; base-uri 'none'\r\n\
    X-Frame-Options: DENY\r\n\
    Referrer-Policy: same-origin\r\n\
    Cross-Origin-Opener-Policy: same-origin\r\n\
    Cross-Origin-Resource-Policy: same-origin\r\n";

/// Only a browser that sends it over HTTPS takes this name, and no other site beside this one can set it.
const COOKIE: &str = "__Host-drip";
/// On the machine itself, without HTTPS.
const LOCAL_COOKIE: &str = "drip";

/// HTML as it stands here, and between it what is in brackets as text.
macro_rules! put {
    ($page:expr;) => {};
    ($page:expr; $html:literal $($rest:tt)*) => {{ $page.html($html); put!($page; $($rest)*); }};
    ($page:expr; ($text:expr) $($rest:tt)*) => {{ $page.text($text); put!($page; $($rest)*); }};
}

/// HTML. What isn't written here in the code is text.
struct Page(String);

impl Page {
    fn html(&mut self, html: &'static str) {
        self.0.push_str(html);
    }

    fn text(&mut self, text: impl Display) {
        let _ = write!(Escaped(&mut self.0), "{text}");
    }

    /// Text that has names between backticks.
    fn said(&mut self, text: &str) {
        for (at, part) in text.split('`').enumerate() {
            match at % 2 {
                1 => put!(self; "<code>" (part) "</code>"),
                _ => self.text(part),
            }
        }
    }
}

struct Escaped<'a>(&'a mut String);

impl Write for Escaped<'_> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        for c in text.chars() {
            match c {
                '&' => self.0.push_str("&amp;"),
                '<' => self.0.push_str("&lt;"),
                '>' => self.0.push_str("&gt;"),
                '"' => self.0.push_str("&quot;"),
                '\'' => self.0.push_str("&#39;"),
                c => self.0.push(c),
            }
        }
        Ok(())
    }
}

/// Who is logged in, with the secret of the cookie.
struct Here {
    name: String,
    secret: String,
}

impl Here {
    /// What a form has to bring along. A foreign page can't know it, and nobody can work out the cookie from it.
    fn token(&self) -> String {
        sha256(format!("drip form\n{}", self.secret).as_bytes()).to_string()
    }
}

fn page(status: u16, body: String) -> Answer {
    let headers =
        format!("Content-Type: text/html; charset=utf-8\r\nCache-Control: no-store\r\n{RULES}");
    Answer {
        headers: Some(headers),
        ..Answer::new(status, body)
    }
}

/// To another page, with a cookie.
fn go(to: &str, cookie: &str) -> Answer {
    let mut answer = page(303, String::new());
    let more = format!("Location: {to}\r\nSet-Cookie: {cookie}\r\n");
    answer.headers.get_or_insert_default().push_str(&more);
    answer
}

/// A whole page. `inside` writes what is in its middle.
fn whole(title: &str, here: Option<&Here>, inside: impl FnOnce(&mut Page)) -> String {
    let mut out = Page(String::new());
    put!(out; "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
        <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<title>" (title) " - Drip releases</title>\n\
        <link rel=\"stylesheet\" href=\"/dashboard/style\">\n</head>\n<body>\n");
    if let Some(here) = here {
        put!(out; "<header>\n<a href=\"/dashboard\">All apps</a>\n<form method=\"post\" action=\"/dashboard/logout\">\
            <input type=\"hidden\" name=\"token\" value=\"" (here.token()) "\"><span class=\"soft\">" (&here.name)
            "</span><button>Log out</button></form>\n</header>\n");
    }
    out.html("<main>\n");
    inside(&mut out);
    out.html("</main>\n</body>\n</html>\n");
    out.0
}

/// The fields of a form. One that comes twice, or bytes that aren't text, make it none.
fn fields(body: &[u8]) -> Option<BTreeMap<String, String>> {
    let text = |part: &str| {
        let mut bytes = vec![];
        let mut rest = part.bytes();
        while let Some(it) = rest.next() {
            bytes.push(match it {
                b'+' => b' ',
                b'%' => {
                    let mut digit = || char::from(rest.next()?).to_digit(16);
                    (digit()? * 16 + digit()?) as u8
                }
                other => other,
            });
        }
        String::from_utf8(bytes).ok()
    };
    let mut all = BTreeMap::new();
    for pair in str::from_utf8(body).ok()?.split('&') {
        let (name, value) = pair.split_once('=')?;
        if all.insert(text(name)?, text(value)?).is_some() {
            return None;
        }
    }
    Some(all)
}

/// The secret in the cookie, if there is one.
fn cookie(head: &Head) -> Option<&str> {
    let all = || {
        head.cookie
            .as_deref()
            .unwrap_or("")
            .split(';')
            .map(str::trim)
    };
    let one = |name: &str| all().find_map(|it| it.strip_prefix(name)?.strip_prefix('='));
    one(COOKIE).or_else(|| one(LOCAL_COOKIE))
}

/// The cookie to set. Whether the browser got here over HTTPS says the address of its own page, because something in front may change all
/// else. When nobody knows, it's as if it had.
fn cookie_for(head: &Head, secret: &str, lasts: u64) -> String {
    let host = head
        .origin
        .as_deref()
        .and_then(|it| it.strip_prefix("http://"));
    let port = |it: &str| it.is_empty() || it.starts_with(':');
    let local = host.is_some_and(|it| {
        let names = ["127.0.0.1", "localhost", "[::1]"];
        names
            .iter()
            .any(|name| it.strip_prefix(name).is_some_and(port))
    });
    let (name, secure) = match local {
        true => (LOCAL_COOKIE, ""),
        false => (COOKIE, "; Secure"),
    };
    format!("{name}={secret}; Path=/; HttpOnly; SameSite=Strict; Max-Age={lasts}{secure}")
}

impl Server {
    /// Every page, also the one that says what went wrong.
    pub fn dashboard(
        &self,
        head: &Head,
        path: &[String],
        connection: &mut Connection,
    ) -> Result<Answer, Stop> {
        let mut here = None;
        let answer = self.page(head, path, connection, &mut here);
        answer.or_else(|Stop(status, why)| {
            if status == 0 {
                return Err(Stop(status, why));
            }
            if status == 500 {
                self.say(&format!("/{}: {why}", head.path.join("/")));
            }
            let title = match status {
                403 => "Nothing was done",
                404 => "There is nothing here",
                409 => "Somebody was faster",
                422 => "This can't be done",
                503 => "Not now",
                _ => "That didn't work",
            };
            let app = path.first().filter(|it| is_app(it));
            let text = whole(title, here.as_ref(), |out| {
                put!(out; "<h1>" (title) "</h1>\n<p class=\"lines\">");
                out.said(&why);
                out.html("</p>\n");
                if let (Some(app), true) = (app, status != 404) {
                    put!(out; "<p><a href=\"/dashboard/" (app) "\">Look at " (app) " again</a></p>\n");
                } else {
                    out.html("<p><a href=\"/dashboard\">All apps</a></p>\n");
                }
            });
            Ok(page(status, text))
        })
    }

    fn page(
        &self,
        head: &Head,
        path: &[String],
        connection: &mut Connection,
        whose: &mut Option<Here>,
    ) -> Result<Answer, Stop> {
        let path: Vec<&str> = path.iter().map(String::as_str).collect();
        let gets = matches!(head.method.as_str(), "GET" | "HEAD");
        if path == ["style"] && gets {
            let mut answer = Answer::new(200, STYLE);
            let kind = "Content-Type: text/css; charset=utf-8\r\nCache-Control: no-cache\r\n";
            answer.headers = Some(kind.into());
            return Ok(answer);
        }
        // A form of another site stops here, before anybody looks at who sends it.
        let foreign = head.site.as_deref().is_some_and(|it| it != "same-origin");
        if !gets && (head.method != "POST" || foreign) {
            let why = "This didn't come from a page of this server";
            return Err(Stop(403, why.into()));
        }
        if path == ["login"] && !gets {
            let form = connection.body(head, MAX_FORM, self.settings.body)?;
            return self.log_in(head, &fields(&form).ok_or(400)?);
        }
        let Some(here) = self.here(head)? else {
            let app = path.first().filter(|it| is_app(it));
            return Ok(login_page(app.copied().unwrap_or(""), foreign, None));
        };
        let here: &Here = whose.insert(here);
        if !gets {
            let form = connection.body(head, MAX_FORM, self.settings.body)?;
            let form = fields(&form).ok_or(400)?;
            let given = form.get("token").and_then(|it| Name::read(it));
            let right = Name::read(&here.token());
            if !given.zip(right).is_some_and(|(a, b)| same(a, b)) {
                let why = "The page that asked for this isn't from your login. Open it again";
                return Err(Stop(403, why.into()));
            }
            return match path[..] {
                ["logout"] => {
                    let ended = self.sessions.end(&here.secret);
                    ended.map_err(|why| self.no_logins(&why))?;
                    Ok(go("/dashboard", &cookie_for(head, "", 0)))
                }
                _ => Err(404.into()),
            };
        }
        let up_to = |text: &str| text.parse::<u64>().map_err(|_| Stop::from(404));
        let text = match path[..] {
            [] => self.apps(here)?,
            [app] => self.app(here, app)?,
            [app, "releases"] => self.releases(here, app, u64::MAX)?,
            [app, "releases", last] => self.releases(here, app, up_to(last)?)?,
            [app, "changes"] => self.changes(here, app, u64::MAX)?,
            [app, "changes", last] => self.changes(here, app, up_to(last)?)?,
            _ => return Err(404.into()),
        };
        Ok(page(200, text))
    }

    fn no_logins(&self, why: &str) -> Stop {
        self.say(why);
        Stop(500, "The server can't read its logins".into())
    }

    fn here(&self, head: &Head) -> Result<Option<Here>, Stop> {
        let Some(secret) = cookie(head) else {
            return Ok(None);
        };
        let name = self.sessions.whose(secret, (self.keeper.now)());
        let name = name.map_err(|why| self.no_logins(&why))?;
        Ok(name.map(|name| Here {
            name,
            secret: secret.into(),
        }))
    }

    fn log_in(&self, head: &Head, form: &BTreeMap<String, String>) -> Result<Answer, Stop> {
        let login = form.get("login").ok_or(400)?;
        let app = form.get("to").filter(|it| is_app(it));
        let app = app.map_or("", String::as_str);
        let name = {
            let _inside = self.tries.enter().ok_or(503)?;
            let name = self.logins.whose(login.trim());
            let name = name.map_err(|why| self.no_logins(&why))?;
            if name.is_none() {
                thread::sleep(WRONG);
            }
            name
        };
        let Some(name) = name else {
            return Ok(login_page(app, false, Some("This login isn't right")));
        };
        let lasts = self.settings.session;
        let secret = self.sessions.begin(&name, (self.keeper.now)(), lasts);
        let secret = secret.map_err(|why| self.no_logins(&why))?;
        if self.settings.log != Log::Off {
            self.say(&format!("{name} logged in to the dashboard"));
        }
        let to = match app {
            "" => "/dashboard".into(),
            app => format!("/dashboard/{app}"),
        };
        Ok(go(&to, &cookie_for(head, &secret, lasts.as_secs())))
    }

    fn apps(&self, here: &Here) -> Result<String, Stop> {
        let now = (self.keeper.now)();
        let books = self.keeper.apps()?.into_iter();
        let books: Vec<_> = books.map(|it| (self.keeper.book(&it), it)).collect();
        Ok(whole("All apps", Some(here), |out| {
            out.html("<h1>All apps</h1>\n");
            if books.is_empty() {
                first_steps(out);
                return;
            }
            out.html("<ul>\n");
            for (book, app) in books {
                put!(out; "<li class=\"card\">\n<h2 class=\"top\"><a href=\"/dashboard/" (&app) "\">" (&app) "</a></h2>\n");
                match book {
                    // One that is damaged doesn't hide the others.
                    Err(why) => {
                        out.html("<p class=\"bad lines\">");
                        out.said(&Stop::from(why).1);
                        out.html("</p>\n");
                    }
                    Ok(book) => {
                        for (name, channel) in &book.state.channels {
                            out.html("<p class=\"lines\">");
                            out.said(&format!("`{name}` {}", has(&book.state, channel)));
                            out.html("</p>\n");
                        }
                        if let Some(last) = told(&book).last() {
                            put!(out; "<p class=\"soft small\">");
                            out.said(&format!(
                                "Last change: {} {}, {}",
                                last.by,
                                last.what,
                                ago(last.at, now)
                            ));
                            out.html("</p>\n");
                        }
                    }
                }
                out.html("</li>\n");
            }
            out.html("</ul>\n");
        }))
    }

    fn app(&self, here: &Here, app: &str) -> Result<String, Stop> {
        let book = self.keeper.book(app)?;
        let (state, now) = (&book.state, (self.keeper.now)());
        let cards = self.cards(&book, u64::MAX, FEW)?;
        Ok(whole(app, Some(here), |out| {
            put!(out; "<h1>" (app) "</h1>\n");
            let count = state.slips.len();
            let end = if count == 1 { "" } else { "s" };
            put!(out; "<p class=\"soft\">" (count) " release" (end) ", " (room(state.room)) " of modules</p>\n<h2>Channels</h2>\n");
            for (name, channel) in &state.channels {
                channel_card(out, state, name, channel, now);
            }
            out.html("<div class=\"card\">\n<p>");
            out.said(&new_ones(state));
            out.html(". Going back always goes to all phones</p>\n</div>\n<h2>Releases</h2>\n");
            if state.slips.is_empty() {
                out.html("<p>None yet. This sends the first one:</p>\n<pre>drip release app.drip AndroidManifest.xml --send</pre>\n");
            }
            show_cards(out, &book, &cards, now);
            if count > FEW {
                put!(out; "<p><a href=\"/dashboard/" (app) "/releases\">All " (count) " releases</a></p>\n");
            }
            out.html("<h2>Changes</h2>\n");
            show_changes(out, &book, u64::MAX, FEW, now);
            if book.count() > FEW as u64 {
                put!(out; "<p><a href=\"/dashboard/" (app) "/changes\">All " (book.count()) " changes</a></p>\n");
            }
        }))
    }

    fn releases(&self, here: &Here, app: &str, last: u64) -> Result<String, Stop> {
        let book = self.keeper.book(app)?;
        let cards = self.cards(&book, last, MANY)?;
        let older = cards
            .last()
            .and_then(|it| book.state.slips.range(..it.0).next_back());
        Ok(whole(&format!("Releases of {app}"), Some(here), |out| {
            put!(out; "<h1>Releases of <a href=\"/dashboard/" (app) "\">" (app) "</a></h1>\n");
            show_cards(out, &book, &cards, (self.keeper.now)());
            if let Some((number, _)) = older {
                put!(out; "<p><a href=\"/dashboard/" (app) "/releases/" (number) "\">Older ones</a></p>\n");
            }
        }))
    }

    fn changes(&self, here: &Here, app: &str, last: u64) -> Result<String, Stop> {
        let book = self.keeper.book(app)?;
        let left = last.min(book.count()).saturating_sub(MANY as u64);
        Ok(whole(&format!("Changes of {app}"), Some(here), |out| {
            put!(out; "<h1>Changes of <a href=\"/dashboard/" (app) "\">" (app) "</a></h1>\n");
            show_changes(out, &book, last, MANY, (self.keeper.now)());
            if left > 0 {
                put!(out; "<p><a href=\"/dashboard/" (app) "/changes/" (left) "\">Older ones</a></p>\n");
            }
        }))
    }

    /// The newest releases up to this number, each with one of its lists: they have the same weight and notes.
    fn cards(&self, book: &Book, last: u64, most: usize) -> Result<Vec<Card>, Stop> {
        let slips = book.state.slips.range(..=last).rev().take(most);
        let some = slips.filter_map(|(number, (_, slip))| {
            let air = |it: &&drip_release::Listed| matches!(it.went, Went::Air(_));
            let listed = slip.lists.iter().find(air).or(slip.lists.first())?;
            let paper = match listed.went {
                Went::Air(signed) => signed,
                Went::Inside | Went::Past => listed.list,
            };
            Some((*number, slip, listed.list, Part::Paper(paper)))
        });
        let some: Vec<_> = some.collect();
        let papers: Vec<Part> = some.iter().map(|it| it.3).collect();
        let papers = self.keeper.parts(&book.state.app, &papers)?;
        let all = some.into_iter().zip(papers);
        let all = all.map(|((number, slip, list, _), paper)| {
            let list = slip.list(list, |_| {
                paper.as_ref().cloned().map_err(ToString::to_string)
            });
            let list = list.ok().and_then(|it| List::decode(&it).ok());
            (number, list)
        });
        Ok(all.collect())
    }
}

/// The number of a release, and a list of it, unless that is lost.
type Card = (u64, Option<List>);

fn login_page(app: &str, foreign: bool, wrong: Option<&'static str>) -> Answer {
    let text = whole("Log in", None, |out| {
        out.html("<div class=\"card login\">\n<h1>Log in</h1>\n");
        if let Some(wrong) = wrong {
            put!(out; "<p class=\"bad\" role=\"alert\">" (wrong) "</p>\n");
        }
        put!(out; "<form class=\"ask\" method=\"post\" action=\"/dashboard/login\">\n\
            <input type=\"hidden\" name=\"to\" value=\"" (app) "\">\n<label>Your login\
            <input type=\"password\" name=\"login\" autocomplete=\"current-password\" required autofocus></label>\n\
            <button class=\"main\">Log in</button>\n</form>\n\
            <p class=\"soft small\">Whoever runs the server makes one with <code>drip-server login</code></p>\n");
        if foreign {
            // The browser keeps the cookie to itself when somebody comes from another site.
            put!(out; "<p class=\"small\">You came from another site. If you are logged in already, <a href=\"/dashboard");
            if !app.is_empty() {
                put!(out; "/" (app));
            }
            out.html("\">go on</a></p>\n");
        }
        out.html("</div>\n");
    });
    page(403, text)
}

fn first_steps(out: &mut Page) {
    out.html(
        "<p>No app is here yet. The first release adds it. On the computer that has the app and its keys:</p>\n<ol class=\"steps\">\n\
        <li>Put the address of this server into <code>release/settings</code><pre>server https://releases.example.com</pre></li>\n\
        <li>Put your login into <code>.keys/login</code>. It never belongs in git</li>\n\
        <li>Send the release<pre>drip release app.drip AndroidManifest.xml --send</pre></li>\n\
        </ol>\n<p>Then the app is here, with its channel <code>main</code>.</p>\n",
    );
}

fn channel_card(out: &mut Page, state: &State, name: &str, channel: &Channel, now: u64) {
    put!(out; "<section class=\"card\">\n<h3>" (name) "</h3>\n<p class=\"lines\">");
    out.said(&format!("It {}", has(state, channel)));
    out.html("</p>\n");
    if let Some(going) = &channel.going {
        // The words above say the same, so nobody has to see it.
        put!(out; "<svg class=\"bar\" viewBox=\"0 0 100 8\" preserveAspectRatio=\"none\" aria-hidden=\"true\">\
            <rect class=\"all\" width=\"100\" height=\"8\"/><rect class=\"part\" width=\"" (going.share) "\" height=\"8\"/></svg>\n");
    }
    if let Some(due) = channel.due() {
        // The program looks only now and then, so a step can be due already.
        let due = if due <= now {
            "now".into()
        } else {
            ago(due, now)
        };
        put!(out; "<p class=\"soft\">The next step comes " (due) "</p>\n");
    }
    let stopped: Vec<String> = stopped(channel).iter().map(u64::to_string).collect();
    if !stopped.is_empty() {
        put!(out; "<p class=\"bad\">Stopped: release " (stopped.join(", ")) "</p>\n");
    }
    out.html("</section>\n");
}

fn show_cards(out: &mut Page, book: &Book, cards: &[Card], now: u64) {
    let state = &book.state;
    // How much each brought is in the log, by its slip.
    let rooms = book.entries().filter_map(|it| match it.change {
        Change::Release(it) => Some((sha256(&it.signed), it.room)),
        _ => None,
    });
    let rooms: BTreeMap<Name, u64> = rooms.collect();
    let newest = state.slips.keys().next_back();
    out.html("<ul>\n");
    for (number, list) in cards {
        let (name, slip) = &state.slips[number];
        put!(out; "<li class=\"card\">\n<div class=\"top\"><h3>Release " (number) ", version <bdi>" (&slip.version) "</bdi></h3>");
        put!(out; "<span class=\"soft\">" (room(rooms.get(name).copied().unwrap_or(0))) " new</span></div>\n");
        put!(out; "<p class=\"soft small\"><bdi>" (&slip.by) "</bdi> made it " (day(slip.at, now)) "</p>\n");
        match list {
            None => out.html("<p class=\"bad\">Its list is missing or damaged here. <code>drip sync</code> on a computer that has it brings it back</p>\n"),
            Some(list) => {
                if list.urgent_at == *number {
                    out.html("<p><strong>Urgent</strong></p>\n");
                } else if list.important_at == *number {
                    out.html("<p><strong>Important</strong></p>\n");
                }
                for (language, note) in &list.notes {
                    put!(out; "<p><span class=\"soft\">" (language) "</span> <bdi>" (note) "</bdi></p>\n");
                }
            }
        }
        if let Some(back) = slip.back_to {
            put!(out; "<p>It went back to the code of release " (back) "</p>\n");
        }
        let places = places(state, *number);
        if !places.is_empty() {
            out.html("<p>");
            out.said(&places);
            out.html("</p>\n");
        }
        if newest != Some(number) {
            back_to(out, slip);
        }
        out.html("</li>\n");
    }
    out.html("</ul>\n");
}

/// `3 hours ago, on 2026-12-26 08:00 UTC`. The clock of a developer can be ahead of this one, and long ago needs no words.
fn day(at: u64, now: u64) -> String {
    let ago = ago(at, now);
    if at > now + 60 || ago == when(at) {
        return format!("on {}", when(at));
    }
    format!("{ago}, on {}", when(at))
}

/// Which channels have it now.
fn places(state: &State, number: u64) -> String {
    let place = |(name, channel): (&String, &Channel)| {
        let going = channel.going.as_ref().filter(|it| it.release == number);
        match going {
            Some(it) => Some(format!("{}% of the phones of `{name}`", it.share)),
            None if channel.at() == number => Some(format!("all phones of `{name}`")),
            None => None,
        }
    };
    let all: Vec<String> = state.channels.iter().filter_map(place).collect();
    match all.is_empty() {
        true => String::new(),
        false => format!("Now for {}", all.join(", and ")),
    }
}

/// The server has no key, so only a command can do it. Somebody copies this into a shell, so a version that could mean more there isn't shown.
fn back_to(out: &mut Page, slip: &Slip) {
    if is_plain(&slip.version) {
        put!(out; "<details><summary>Go back to it</summary>\n<p>That makes a new release with this code, and needs the key of the app. \
            So it's done on the computer that has it:</p>\n<pre>drip rollback app.drip AndroidManifest.xml --to " (&slip.version) " --send</pre></details>\n");
    }
}

fn show_changes(out: &mut Page, book: &Book, last: u64, most: usize, now: u64) {
    out.html("<ul class=\"changes\">\n");
    let all = told(book);
    let some = all.iter().rev().filter(|it| it.number <= last).take(most);
    for it in some {
        put!(out; "<li><bdi>" (&it.by) "</bdi> ");
        out.said(&it.what);
        put!(out; "<br><span class=\"soft small\">" (day(it.at, now)) "</span></li>\n");
    }
    out.html("</ul>\n");
}
