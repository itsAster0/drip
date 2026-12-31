//! The pages for a browser: plain HTML without a script. Whatever comes from outside goes through [`Page::text`], and HTML itself can only
//! be written down in this file. `docs/server.md` says what each page is for and how one logs in.

use std::collections::BTreeMap;
use std::fmt::{self, Display, Write};
use std::thread;
use std::time::Duration;

use drip_engine::release::{List, Name, Rule, sha256};
use drip_release::{BackTo, Slip, Went, when};

use crate::guard::read_guard;
use crate::http::{Answer, Connection, Head};
use crate::keeper::{Part, Trouble, is_seen};
use crate::settings::{Sessions, same};
use crate::state::{
    Book, Change, Channel, MAIN, Shares, State, is_app, is_slug, preview_slug, read_preview_ttl,
    read_remind, shown_span,
};
use crate::store::is_plain;
use crate::time::{Hours, LocalZone, parse_moment};
use crate::words::{
    ago, behind_warning, guarded, has, named, new_ones, phones, room, stopped, told, will,
};
use crate::{Server, Stop};

/// The first name in the path of each page. No app can have it, because the id of an app has a point.
pub const PATH: &str = "dashboard";
/// How many wrong logins wait for their answer at once, and for how long.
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

/// A browser takes this name only over HTTPS, and no other site beside this one can set it.
const COOKIE: &str = "__Host-drip";
/// With `https off`, to try a server on its own machine.
const LOCAL_COOKIE: &str = "drip";

/// HTML as it stands here, and between it what is in brackets as text.
macro_rules! put {
    ($page:expr;) => {};
    ($page:expr; $html:literal $($rest:tt)*) => {{ $page.html($html); put!($page; $($rest)*); }};
    ($page:expr; ($text:expr) $($rest:tt)*) => {{ $page.text($text); put!($page; $($rest)*); }};
}

#[path = "switch_page.rs"]
mod switch_page;

/// HTML. What isn't written here in the code is text.
struct Page(String);

mod counts;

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

/// To another page, maybe with a cookie.
fn go(to: &str, cookie: Option<&str>) -> Answer {
    let mut answer = page(303, String::new());
    let cookie = cookie.map(|it| format!("Set-Cookie: {it}\r\n"));
    let more = format!("Location: {to}\r\n{}", cookie.unwrap_or_default());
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
pub fn fields(body: &[u8]) -> Option<Form> {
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
fn cookie(head: &Head, https: bool) -> Option<&str> {
    let mut all = head.cookie.as_deref()?.split(';').map(str::trim);
    let name = if https { COOKIE } else { LOCAL_COOKIE };
    all.find_map(|it| it.strip_prefix(name)?.strip_prefix('='))
}

/// The cookie to set. A setting says whether HTTPS is in front, because a header could come from anybody.
fn cookie_for(https: bool, secret: &str, lasts: u64) -> String {
    let (name, secure) = match https {
        true => (COOKIE, "; Secure"),
        false => (LOCAL_COOKIE, ""),
    };
    format!("{name}={secret}; Path=/; HttpOnly; SameSite=Strict; Max-Age={lasts}{secure}")
}

/// From `/` to the pages.
pub fn from_above() -> Answer {
    go("/dashboard", None)
}

/// Whether an Android application id can be used as an RFC 3986 URI scheme (`<app>://preview/<slug>`).
/// Application ids with `_` (or not starting with an ASCII letter) are not valid URI schemes.
fn can_be_scheme(app: &str) -> bool {
    let mut bytes = app.bytes();
    bytes.next().is_some_and(|b| b.is_ascii_alphabetic())
        && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'.')
}

impl Server {
    /// Public landing page for `/<app>/preview/<slug>`. No scripts, strict CSP, never cached, and
    /// reveals only the app id, slug and end time. Never reveals whether a missing slug once existed.
    pub(crate) fn preview_page(&self, app: &str, slug: &str) -> Answer {
        let now = (self.keeper.now)();
        let style = self.settings.dashboard;
        let active_end = is_slug(slug)
            .then(|| {
                let book = self.keeper.book(app).ok()?;
                let channel_name = format!("preview/{slug}");
                let channel = book.state.channels.get(&channel_name)?;
                channel.expires_at.filter(|&end| end > now)
            })
            .flatten();
        let make = |title: &str, body: &dyn Fn(&mut Page)| {
            let mut out = Page(String::new());
            put!(out; "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
                <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<title>" (title) "</title>\n");
            if style {
                out.html("<link rel=\"stylesheet\" href=\"/dashboard/style\">\n");
            }
            out.html("</head>\n<body>\n<main>\n");
            body(&mut out);
            out.html("</main>\n</body>\n</html>\n");
            out.0
        };
        let Some(end) = active_end else {
            let text = make("Preview not found", &|out| {
                out.html("<div class=\"card\">\n<h1>Preview not found</h1>\n<p>This preview isn't here.</p>\n</div>\n");
            });
            return page(404, text);
        };
        let channel_name = format!("preview/{slug}");
        let text = make(&format!("Preview {slug} - {app}"), &|out| {
            put!(out; "<div class=\"card\">\n<h1>" (app) "</h1>\n<p>Preview <code>" (slug) "</code></p>\n\
                <p class=\"soft\">Ends on " (when(end)) "</p>\n");
            if can_be_scheme(app) {
                let scheme = app.to_ascii_lowercase();
                put!(out; "<p><a class=\"button\" href=\"" (&scheme) "://preview/" (slug) "\">Open in " (app) "</a></p>\n\
                    <p class=\"soft small\">Or join <code>" (&channel_name) "</code> in the app.</p>\n");
            } else {
                put!(out; "<p>Join <code>" (&channel_name) "</code> in the app.</p>\n");
            }
            out.html("</div>\n");
        });
        page(200, text)
    }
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
            // Somebody who types the address comes from nowhere, which is `none`, and has the cookie.
            let link = matches!(head.site.as_deref(), Some("cross-site" | "same-site"));
            return Ok(login_page(app.copied().unwrap_or(""), link, None));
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
                    self.sessions().end(&here.secret)?;
                    let gone = cookie_for(self.settings.https, "", 0);
                    Ok(go("/dashboard", Some(&gone)))
                }
                [app, "ask"] => self.before(here, app, &form),
                [app, "do"] => self.change(here, app, &form),
                _ => Err(404.into()),
            };
        }
        let up_to = |text: &str| text.parse::<u64>().map_err(|_| Stop::from(404));
        let text = match path[..] {
            [] => self.apps(here)?,
            [app] => self.app(here, app)?,
            [app, "counts"] => self.counts_page(here, app)?,
            [app, "releases"] => self.releases(here, app, u64::MAX)?,
            [app, "releases", last] => self.releases(here, app, up_to(last)?)?,
            [app, "switches"] => self.switches_page(here, app, 0)?,
            [app, "switches", skip] => {
                self.switches_page(here, app, skip.parse().map_err(|_| 404)?)?
            }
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

    fn sessions(&self) -> Sessions<'_> {
        Sessions {
            store: &*self.keeper.store,
            logins: &self.logins,
        }
    }

    fn here(&self, head: &Head) -> Result<Option<Here>, Stop> {
        let Some(secret) = cookie(head, self.settings.https) else {
            return Ok(None);
        };
        let name = self.sessions().whose(secret, (self.keeper.now)())?;
        Ok(name.map(|name| Here {
            name,
            secret: secret.into(),
        }))
    }

    fn log_in(&self, head: &Head, form: &Form) -> Result<Answer, Stop> {
        let login = form.get("login").ok_or(400)?;
        let app = form.get("to").filter(|it| is_app(it));
        let app = app.map_or("", String::as_str);
        // The browser would drop the cookie, and nobody would know why. A header only makes this stricter.
        let plain = head
            .origin
            .as_deref()
            .is_some_and(|it| it.starts_with("http://"));
        if self.settings.https && plain {
            let why = "This page came without HTTPS, so a login could be read on its way\n  Fix: open it with `https://`. To try a server on its own machine, `https off` in `settings`";
            return Err(Stop(403, why.into()));
        }
        let name = self.logins.whose(login.trim());
        let name = name.map_err(|why| self.no_logins(&why))?;
        let lasts = self.settings.session;
        let begun = match &name {
            Some(name) => self.sessions().begin(name, (self.keeper.now)(), lasts)?,
            None => None,
        };
        // A right one never waits for the wrong ones, or a stranger could keep the owner out with them.
        let Some((name, secret)) = name.zip(begun) else {
            let Some(_inside) = self.tries.enter() else {
                let why = "Too many wrong logins are here. A right one doesn't have to wait";
                return Err(Stop(503, why.into()));
            };
            thread::sleep(WRONG);
            return Ok(login_page(app, false, Some("This login isn't right")));
        };
        self.say(&format!("{name} logged in to the dashboard"));
        let to = match app {
            "" => "/dashboard".into(),
            app => format!("/dashboard/{app}"),
        };
        let cookie = cookie_for(self.settings.https, &secret, lasts.as_secs());
        Ok(go(&to, Some(&cookie)))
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
                            if preview_slug(name).is_some() {
                                continue;
                            }
                            out.html("<p class=\"lines\">");
                            out.said(&format!("`{name}` {}", has(&book.state, channel)));
                            out.html("</p>\n");
                            if let Some(warn) = behind_warning(&book.state, name, channel, now) {
                                out.html("<p class=\"bad lines\">");
                                out.said(&warn);
                                out.html("</p>\n");
                            }
                        }
                        let previews = book.state.preview_count();
                        if previews > 0 {
                            let end = if previews == 1 { "" } else { "s" };
                            put!(out; "<p class=\"soft small\">" (previews) " active preview" (end) "</p>\n");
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
        let asks = Asks {
            here,
            app,
            seen: book.count(),
        };
        Ok(whole(app, Some(here), |out| {
            put!(out; "<h1>" (app) "</h1>\n");
            put!(out; "<p><a href=\"/dashboard/" (app) "/counts\">Counts and memory</a></p>");
            put!(out;"<p><a href=\"/dashboard/" (app) "/switches\">Switches</a></p>\n");
            let count = state.slips.len();
            let end = if count == 1 { "" } else { "s" };
            put!(out; "<p class=\"soft\">" (count) " release" (end) ", " (room(state.room)) " of modules</p>\n<h2>Channels</h2>\n");
            for (name, channel) in &state.channels {
                if preview_slug(name).is_none() {
                    channel_card(out, &asks, state, name, channel, now);
                }
            }
            out.html("<section class=\"card\">\n<h3>New releases</h3>\n<p>");
            out.said(&new_ones(state));
            out.html(". Going back always goes to all phones</p>\n");
            let remind = state
                .remind
                .map(|secs| format!("after {}", shown_span(secs)))
                .unwrap_or_else(|| "never".into());
            put!(out; "<p class=\"soft small\">Phones outside a rule warn " (remind) "</p>\n");
            out.html("<details><summary>Let them go somewhere else</summary>\n");
            asks.form(out, "new", |out| {
                out.html("<label>Channel<select name=\"channel\">");
                for name in state
                    .channels
                    .keys()
                    .filter(|it| preview_slug(it).is_none())
                {
                    match *name == state.new_to {
                        true => out.html("<option selected>"),
                        false => out.html("<option>"),
                    }
                    put!(out; (name) "</option>");
                }
                out.html("</select></label>\n");
                share_field(out, &state.new_shares.to_string());
                rule_field(out, &state.new_rule.to_string());
                let hours = state.new_hours.map(|h| h.to_string()).unwrap_or_default();
                steps_field(out, &hours);
                out.html("<button>Change it</button>");
            });
            out.html(
                "</details>\n<details><summary>Remind about phones outside a rule</summary>\n",
            );
            asks.form(out, "remind", |out| {
                let current = state
                    .remind
                    .map(shown_span)
                    .unwrap_or_else(|| "off".into());
                put!(out; "<label>Warn after (such as 30d, or off)<input name=\"remind\" value=\"" (current) "\" autocomplete=\"off\" spellcheck=\"false\" required></label>\n<button>Change it</button>");
            });
            out.html("</details>\n<details><summary>Make a new channel</summary>\n");
            asks.form(out, "channel", |out| {
                out.html("<label>Its name, with a-z, 0-9 and -<input name=\"channel\" maxlength=\"30\" autocomplete=\"off\" autocapitalize=\"off\" \
                    spellcheck=\"false\" required></label>\n<button>Make it</button>");
            });
            out.html("</details>\n</section>\n<h2>Previews</h2>\n");
            let previews: Vec<(&String, &str, &Channel)> = state
                .channels
                .iter()
                .filter_map(|(name, channel)| Some((name, preview_slug(name)?, channel)))
                .collect();
            if previews.is_empty() {
                out.html("<p class=\"soft\">None active. <code>drip preview app.drip AndroidManifest.xml &lt;name&gt;</code> starts one.</p>\n");
            } else {
                for (name, slug, channel) in previews {
                    preview_card(out, &asks, state, name, slug, channel, now);
                }
            }
            out.html("<h2>Releases</h2>\n");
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

    /// What a change would do. Nothing is done yet.
    fn before(&self, here: &Here, app: &str, form: &Form) -> Result<Answer, Stop> {
        let book = self.keeper.book(app)?;
        let seen: u64 = form.get("seen").and_then(|it| it.parse().ok()).ok_or(400)?;
        is_seen(&book, seen)?;
        let state = &book.state;
        let (name, change) = wanted(state, form)?;
        let mut then = state.clone();
        let done = then.apply(&change, (self.keeper.now)());
        done.map_err(|why| Stop(422, why))?;
        let text = whole("Do it?", Some(here), |out| {
            put!(out; "<h1>" (app) ": do it?</h1>\n<div class=\"card\">\n");
            let preview = will(state, &then, &name, &change);
            if matches!(change, Change::Switch(..)) {
                // Backticks and repeated spaces can be part of the value itself.
                put!(out; "<pre>" (preview) "</pre>\n");
            } else {
                // What belongs to the line before begins with a space.
                let mut open = false;
                for line in preview.lines() {
                    match (line.starts_with(' '), open) {
                        (true, _) => out.html("\n"),
                        (false, true) => out.html("</p>\n<p class=\"lines\">"),
                        (false, false) => out.html("<p class=\"lines\">"),
                    }
                    open = true;
                    out.said(line);
                }
                out.html("</p>\n");
            }
            out.html("<p><strong>");
            out.said(&phones(state, &then, &name, &change));
            out.html("</strong></p>\n");
            if let Change::Switch(_, crate::switches::Action::Set(_, p)) = &change {
                bar(out, p.shares.now);
            } else if !matches!(change, Change::Switch(..))
                && let Some(going) = then.channels.get(&name).and_then(|it| it.going.as_ref())
            {
                bar(out, going.share);
            }
            let back = if matches!(change, Change::Switch(..)) {
                "/switches"
            } else {
                ""
            };
            put!(out; "<form class=\"ask\" method=\"post\" action=\"/dashboard/" (app) "/do\">\n\
                <input type=\"hidden\" name=\"token\" value=\"" (here.token()) "\"><input type=\"hidden\" name=\"seen\" value=\"" (seen) "\">\
                <input type=\"hidden\" name=\"change\" value=\"" (change.encode().trim_end()) "\">\n\
                <button class=\"main\">Yes, do it</button> <a href=\"/dashboard/" (app) (back) "\">No, go back</a>\n</form>\n</div>\n");
        });
        Ok(page(200, text))
    }

    fn change(&self, here: &Here, app: &str, form: &Form) -> Result<Answer, Stop> {
        let seen: u64 = form.get("seen").and_then(|it| it.parse().ok()).ok_or(400)?;
        let change = form.get("change").map(|it| format!("{it}\n"));
        let change = change.and_then(|it| Change::decode(&it)).ok_or(400)?;
        let (book, late) = match self.keeper.ask(app, seen, &change, &here.name) {
            Ok(done) => {
                let book = done.book.clone();
                (book, self.changed(seen, done)?.body)
            }
            // Somebody pressed the button twice, or the first answer was lost. What they wanted is what happened.
            Err(why @ Trouble::Changed(_)) => {
                let book = self.keeper.book(app)?;
                let next = book.entries().nth(seen as usize);
                if next.is_none_or(|it| it.by != here.name || it.change != change) {
                    return Err(why.into());
                }
                (book, vec![])
            }
            Err(why) => return Err(why.into()),
        };
        let text = whole("Done", Some(here), |out| {
            out.html("<h1>Done</h1>\n<div class=\"card\">\n");
            if let Some(it) = told(&book).iter().find(|it| it.number == seen + 1) {
                put!(out; "<p><bdi>" (&it.by) "</bdi> ");
                out.said(&it.what);
                out.html("</p>\n");
            }
            if !late.is_empty() {
                out.html("<p class=\"bad lines\">It's written down, and phones get it as soon as the server can: ");
                out.said(&String::from_utf8_lossy(&late));
                out.html("</p>\n");
            }
            if matches!(change, Change::Switch(..)) {
                put!(out;"<p><a href=\"/dashboard/" (app) "/switches\">Back to switches</a></p>");
            }
            put!(out; "<p><a href=\"/dashboard/" (app) "\">Back to " (app) "</a></p>\n</div>\n");
        });
        Ok(page(200, text))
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

pub type Form = BTreeMap<String, String>;

/// The change that a form asks for, with its channel.
fn wanted(state: &State, form: &Form) -> Result<(String, Change), Stop> {
    let field = |name: &str| form.get(name).map(|it| it.trim()).ok_or(Stop::from(400));
    let shares = || Shares::read(field("share")?).map_err(|why| Stop(422, why));
    let opt_rule = |default: Rule| -> Result<Rule, Stop> {
        match form.get("rule").map(|it| it.trim()) {
            None => Ok(default),
            Some("") => Ok(Rule::all()),
            Some(raw) if raw.eq_ignore_ascii_case("all") => Ok(Rule::all()),
            Some(raw) => Rule::read(raw).map_err(|why| Stop(422, why)),
        }
    };
    let opt_steps = |default: Option<Hours>| -> Result<Option<Hours>, Stop> {
        match form.get("steps").map(|it| it.trim()) {
            None => Ok(default),
            Some("") => Ok(None),
            Some(raw) => Hours::read(raw, 0).map_err(|why| Stop(422, why)),
        }
    };
    let opt_at = || -> Result<Option<u64>, Stop> {
        match form.get("at").map(|it| it.trim()) {
            None | Some("") => Ok(None),
            Some(raw) => parse_moment(raw, &LocalZone::utc())
                .map(Some)
                .map_err(|why| Stop(422, why)),
        }
    };
    let what = field("what")?;
    if let Some(action) = what.strip_prefix("switch-") {
        return switch_page::wanted(&state.switches, action, form);
    }
    if what == "remind" {
        let limit = read_remind(field("remind")?).map_err(|why| Stop(422, why))?;
        return Ok((String::new(), Change::Remind(limit)));
    }
    let channel = field("channel")?.to_string();
    let name = channel.clone();
    let change = match what {
        "guard" => {
            let guard = read_guard(field("guard")?).map_err(|why| Stop(422, why))?;
            Change::Guard(channel, guard)
        }
        "stop" => Change::Stop(channel),
        "revert" => Change::Revert {
            channel,
            release: field("release")?.parse().map_err(|_| 400)?,
        },
        "revert_bad" => Change::RevertBad(channel, field("on")? == "yes"),
        "cancel" => Change::Cancel(channel),
        "share" => {
            let shares = shares()?;
            let going = state.see(&name).ok().and_then(|it| it.going.as_ref());
            let rule = opt_rule(going.map_or_else(Rule::all, |it| it.rule.clone()))?;
            let hours = opt_steps(going.and_then(|it| it.hours))?;
            let at = opt_at()?;
            Change::Share {
                channel,
                shares,
                rule,
                hours,
                at,
            }
        }
        "next" => {
            let there = state.see(&name).map_err(|why| Stop(422, why))?;
            let Some(going) = &there.going else {
                return Err(Stop(422, format!("`{name}` has no plan")));
            };
            let Some((next, then)) = going.then.split_first() else {
                return Err(Stop(422, format!("`{name}` has no plan")));
            };
            let shares = Shares {
                now: next.share,
                then: then.to_vec(),
            };
            Change::Share {
                channel,
                shares,
                rule: going.rule.clone(),
                hours: going.hours,
                at: None,
            }
        }
        "give" => Change::Give {
            channel,
            release: field("release")?.parse().map_err(|_| 400)?,
            shares: shares()?,
            rule: opt_rule(Rule::all())?,
            hours: opt_steps(None)?,
            at: opt_at()?,
        },
        "new" => Change::New {
            channel,
            shares: shares()?,
            rule: opt_rule(state.new_rule.clone())?,
            hours: opt_steps(state.new_hours)?,
        },
        "channel" => Change::Channel(channel),
        "preview" => Change::Preview {
            channel,
            ttl: read_preview_ttl(field("ttl")?).map_err(|why| Stop(422, why))?,
        },
        "expire" => Change::Expire(channel),
        _ => return Err(400.into()),
    };
    Ok((name, change))
}

/// Writes the forms of one app.
struct Asks<'a> {
    here: &'a Here,
    app: &'a str,
    /// The number of the last change on this page.
    seen: u64,
}

impl Asks<'_> {
    fn form(&self, out: &mut Page, what: &'static str, fields: impl FnOnce(&mut Page)) {
        put!(out; "<form class=\"ask\" method=\"post\" action=\"/dashboard/" (self.app) "/ask\">\n\
            <input type=\"hidden\" name=\"token\" value=\"" (self.here.token()) "\"><input type=\"hidden\" name=\"seen\" value=\"" (self.seen) "\">\
            <input type=\"hidden\" name=\"what\" value=\"" (what) "\">\n");
        fields(out);
        out.html("\n</form>\n");
    }
}

fn share_field(out: &mut Page, value: &str) {
    put!(out; "<label>Percent of its phones, such as 10, 50 after 6h, 100 after 1d\
        <input name=\"share\" value=\"" (value) "\" autocomplete=\"off\" required></label>\n");
}

fn rule_field(out: &mut Page, value: &str) {
    put!(out; "<label>Only for phones that fit (empty for all), such as android 12.., language hi en\
        <input name=\"rule\" value=\"" (value) "\" autocomplete=\"off\" spellcheck=\"false\"></label>\n");
}

fn at_field(out: &mut Page) {
    out.html(
        "<label>Begin at (UTC, empty for now), such as 2026-12-28 09:00\
        <input name=\"at\" value=\"\" autocomplete=\"off\" spellcheck=\"false\"></label>\n",
    );
}

fn steps_field(out: &mut Page, value: &str) {
    put!(out; "<label>Step hours (empty for any; UTC unless offset given), such as mon-fri 9-17 +05:30\
        <input name=\"steps\" value=\"" (value) "\" autocomplete=\"off\" spellcheck=\"false\"></label>\n");
}

fn in_channel(out: &mut Page, name: &str) {
    put!(out; "<input type=\"hidden\" name=\"channel\" value=\"" (name) "\">");
}

/// The words beside it say the same, so nobody has to see it.
fn bar(out: &mut Page, share: u8) {
    put!(out; "<svg class=\"bar\" viewBox=\"0 0 100 8\" preserveAspectRatio=\"none\" aria-hidden=\"true\">\
        <rect class=\"all\" width=\"100\" height=\"8\"/><rect class=\"part\" width=\"" (share) "\" height=\"8\"/></svg>\n");
}

fn login_page(app: &str, link: bool, wrong: Option<&'static str>) -> Answer {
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
        if link {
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

fn channel_card(
    out: &mut Page,
    asks: &Asks,
    state: &State,
    name: &str,
    channel: &Channel,
    now: u64,
) {
    put!(out; "<section class=\"card\" aria-label=\"" (name) "\">\n<h3>" (name) "</h3>\n<p class=\"lines\">");
    out.said(&format!("It {}", has(state, channel)));
    out.html("</p>\n");
    if let Some(going) = &channel.going {
        bar(out, going.share);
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
    if let Some(waiting) = &channel.waiting {
        let starts = if waiting.at <= now {
            "now".into()
        } else {
            ago(waiting.at, now)
        };
        put!(out; "<p class=\"soft\">Release " (waiting.release) " begins " (starts) "</p>\n");
    }
    if let Some(warn) = behind_warning(state, name, channel, now) {
        out.html("<p class=\"bad lines\">");
        out.said(&warn);
        out.html("</p>\n");
    }
    let stopped = stopped(channel);
    if !stopped.is_empty() {
        let all: Vec<String> = stopped.iter().map(u64::to_string).collect();
        put!(out; "<p class=\"bad\">Stopped: release " (all.join(", ")) "</p>\n");
    }
    out.html("<div class=\"row\">\n");
    match &channel.going {
        Some(going) => {
            if let Some(next) = going.then.first() {
                asks.form(out, "next", |out| {
                    in_channel(out, name);
                    put!(out; "<button class=\"main\">Go on to " (next.share) "% now</button>");
                });
            }
            if going.then.first().is_none_or(|it| it.share < 100) || !going.rule.is_empty() {
                asks.form(out, "share", |out| {
                    in_channel(out, name);
                    out.html("<input type=\"hidden\" name=\"share\" value=\"100\"><input type=\"hidden\" name=\"rule\" value=\"\"><input type=\"hidden\" name=\"steps\" value=\"\"><button>Give it to all phones</button>");
                });
            }
        }
        // After a stop, the same release can go on.
        None => {
            if let Some(last) = stopped.last() {
                asks.form(out, "give", |out| {
                    in_channel(out, name);
                    put!(out; "<input type=\"hidden\" name=\"release\" value=\"" (last) "\">");
                    share_field(out, "10");
                    rule_field(out, "");
                    at_field(out);
                    steps_field(out, "");
                    put!(out; "<button>Go on with release " (last) "</button>");
                });
            }
        }
    }
    if let Some(waiting) = &channel.waiting {
        asks.form(out, "cancel", |out| {
            in_channel(out, name);
            put!(out; "<button>Take back release " (waiting.release) "</button>");
        });
    }
    if channel.newest() > 0 {
        asks.form(out, "stop", |out| {
            in_channel(out, name);
            put!(out; "<button class=\"stop\">Stop release " (channel.newest()) "</button>");
        });
    }
    let back = state.can_take_back(name);
    if let Ok(release) = back {
        asks.form(out, "revert", |out| {
            in_channel(out, name);
            put!(out; "<input type=\"hidden\" name=\"release\" value=\"" (release) "\"><button class=\"stop\">Bring back phones on release " (release) "</button>");
        });
    }
    out.html("</div>\n");
    if let Err(why) = back
        && channel.top() > 0
    {
        out.html("<p class=\"soft small lines\">");
        out.said(&why);
        out.html("</p>\n");
    }
    if let Some(going) = &channel.going {
        out.html("<details><summary>Change the share, rule or hours</summary>\n");
        asks.form(out, "share", |out| {
            in_channel(out, name);
            let shares = Shares {
                now: going.share,
                then: going.then.clone(),
            };
            share_field(out, &shares.to_string());
            rule_field(out, &going.rule.to_string());
            at_field(out);
            let hours = going.hours.map(|h| h.to_string()).unwrap_or_default();
            steps_field(out, &hours);
            out.html("<button>Change it</button>");
        });
        out.html("</details>\n");
    }
    out.html(
        "<details><summary>Stop a bad release by itself</summary>\n<p class=\"soft small\">Now ",
    );
    out.said(&guarded(name, channel));
    out.html("</p>\n");
    asks.form(out, "guard", |out| {
        in_channel(out, name);
        let guard = channel.guard.unwrap_or(crate::guard::USUAL);
        put!(out; "<label>When, such as 2% 2x from 200, or off<input name=\"guard\" value=\"" (guard) "\" autocomplete=\"off\" spellcheck=\"false\" required></label>\n<button>Change it</button>");
    });
    if channel.guard.is_some() {
        asks.form(out, "revert_bad", |out| {
            in_channel(out, name);
            let (on, text) = match channel.revert_bad {
                true => ("no", "Only stop it"),
                false => ("yes", "Also bring back phones that have it"),
            };
            put!(out; "<input type=\"hidden\" name=\"on\" value=\"" (on) "\"><button>" (text) "</button>");
        });
    }
    out.html("</details>\n");
    let newer = state.slips.range(channel.at() + 1..).rev().take(MANY);
    let going = channel.going.as_ref().map(|it| it.release);
    let newer: Vec<u64> = newer
        .filter(|(number, (_, slip))| slip.preview.is_none() && !state.taken_back.contains(number))
        .map(|it| *it.0)
        .filter(|it| Some(*it) != going)
        .collect();
    if !newer.is_empty() {
        out.html("<details><summary>Give it another release</summary>\n");
        asks.form(out, "give", |out| {
            in_channel(out, name);
            out.html("<label>Release<select name=\"release\">");
            for it in newer {
                put!(out; "<option value=\"" (it) "\">" (named(state, it)) "</option>");
            }
            out.html("</select></label>\n");
            share_field(
                out,
                if name == MAIN {
                    "10, 100 after 1d"
                } else {
                    "100"
                },
            );
            rule_field(out, "");
            at_field(out);
            steps_field(out, "");
            out.html("<button>Give it</button>");
        });
        out.html("</details>\n");
    }
    out.html("</section>\n");
}

fn preview_card(
    out: &mut Page,
    asks: &Asks,
    state: &State,
    name: &str,
    slug: &str,
    channel: &Channel,
    now: u64,
) {
    put!(out; "<section class=\"card\" aria-label=\"" (name) "\">\n<div class=\"top\"><h3>" (name) "</h3>\
        <a href=\"/" (asks.app) "/preview/" (slug) "\">Landing page</a></div>\n<p class=\"lines\">");
    out.said(&format!("It {}", has(state, channel)));
    out.html("</p>\n");
    if let Some(end) = channel.expires_at {
        if end <= now {
            put!(out; "<p class=\"soft\">Ended on " (when(end)) "</p>\n");
        } else {
            put!(out; "<p class=\"soft\">Ends " (ago(end, now)) ", on " (when(end)) "</p>\n");
        }
    }
    out.html("<div class=\"row\">\n");
    asks.form(out, "expire", |out| {
        in_channel(out, name);
        out.html("<button class=\"stop\">End now</button>");
    });
    out.html("</div>\n<details><summary>Give it more time</summary>\n");
    asks.form(out, "preview", |out| {
        in_channel(out, name);
        out.html("<label>Keep for (1h to 90d, such as 14d)<input name=\"ttl\" value=\"14d\" autocomplete=\"off\" spellcheck=\"false\" required></label>\n<button>Give it more time</button>");
    });
    out.html("</details>\n</section>\n");
}

fn show_cards(out: &mut Page, book: &Book, cards: &[Card], now: u64) {
    let state = &book.state;
    // How much each brought is in the log, by its slip.
    let rooms = book.entries().filter_map(|it| match it.change {
        Change::Release(it) => Some((sha256(&it.signed), it.room)),
        _ => None,
    });
    let rooms: BTreeMap<Name, u64> = rooms.collect();
    let newest = state
        .slips
        .iter()
        .rev()
        .find(|(_, (_, s))| s.preview.is_none())
        .map(|(number, _)| number);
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
            match back {
                BackTo::Release(to) => {
                    put!(out; "<p>It went back to the code of release " (to) "</p>\n");
                }
                BackTo::App => {
                    out.html(
                        "<p>It went back to the release inside each app, without a download</p>\n",
                    );
                }
            }
        }
        if let Some(slug) = &slip.preview {
            put!(out; "<p>Preview for <code>preview/" (slug) "</code></p>\n");
        }
        if let Some(of) = slip.refresh_of {
            put!(out; "<p>It refreshed release " (of) " with a new date</p>\n");
        }
        let places = places(state, *number);
        if !places.is_empty() {
            out.html("<p>");
            out.said(&places);
            out.html("</p>\n");
        }
        if newest != Some(number) && slip.preview.is_none() {
            back_to(out, state, slip);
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

/// Which channels have it now, or are waiting to begin it.
fn places(state: &State, number: u64) -> String {
    let place = |(name, channel): (&String, &Channel)| {
        let going = channel.going.as_ref().filter(|it| it.release == number);
        match going {
            Some(it) if it.rule.is_empty() => {
                Some(format!("{}% of the phones of `{name}`", it.share))
            }
            Some(it) if it.share == 100 => {
                Some(format!("all phones of `{name}` with {}", it.rule.words()))
            }
            Some(it) => Some(format!(
                "{}% of the phones of `{name}` with {}",
                it.share,
                it.rule.words()
            )),
            None if channel.at() == number => Some(format!("all phones of `{name}`")),
            None => None,
        }
    };
    let live: Vec<String> = state.channels.iter().filter_map(place).collect();
    let waiting: Vec<String> = state
        .channels
        .iter()
        .filter_map(|(name, channel)| {
            let w = channel.waiting.as_ref().filter(|it| it.release == number)?;
            Some(format!("`{name}` on {}", when(w.at)))
        })
        .collect();
    let mut parts = vec![];
    if !live.is_empty() {
        parts.push(format!("Now for {}", live.join(", and ")));
    }
    if !waiting.is_empty() {
        parts.push(format!("Waiting for {}", waiting.join(", and ")));
    }
    parts.join(". ")
}

/// The server has no key, so only a command can do it. Somebody copies this into a shell, so a version that could mean more there isn't shown.
fn back_to(out: &mut Page, state: &State, slip: &Slip) {
    if state.is_to_app(slip.number) {
        out.html("<details><summary>Go back to it</summary>\n<p>That makes a new release that runs what is inside each app, and needs the key of the app. \
            So it's done on the computer that has it:</p>\n<pre>drip rollback app.drip AndroidManifest.xml --to-app --send</pre></details>\n");
    } else if is_plain(&slip.version) {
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
