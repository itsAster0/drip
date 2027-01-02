//! Browser pages for a release server: plain HTML without a script, at `/ext/dashboard`.
//!
//! Everything that comes from outside goes through [`Page::text`], except for the HTML
//! written down here. Each page and each button acts as the person whose login made the
//! session, with a [`drip_server_core::Context`] that has exactly their rights.
use std::collections::BTreeMap;
use std::fmt::{self, Display, Write};
use std::io;
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::Duration;

use drip_engine::release::Name;
use drip_engine::release::sha256;
use drip_server_core::{
    Actor, Builder, Context, Core, Json, Query, Request, Response, Store, Trouble, View, is_app,
};

use crate::counts::Counts;
use crate::logins::{Logins, word_of};
use crate::outside;
use crate::outside_logins;
use crate::{Own, Setup};

/// How many wrong logins wait at once, and for how long.
pub(crate) const TRIES: usize = 4;
pub(crate) const WRONG: Duration = Duration::from_secs(1);
/// The most bytes of a form.
const MAX_FORM: usize = 8 << 10;
/// The most bytes of one session file.
const MAX_SESSION: usize = 8 << 10;
/// How many releases and changes are on one page.
pub(crate) const MANY: usize = 50;
const FEW: usize = 10;
/// How long a session lasts.
const SESSION_SECS: u64 = 7 * 86_400;

pub(crate) const BAD_REQUEST: &str = "This isn't a request that this server reads";
const STYLE: &str = include_str!("dashboard/style.css");
const CSP: &str = "default-src 'none'; style-src 'self'; form-action 'self'; frame-ancestors 'none'; base-uri 'none'";
const COOKIE: &str = "__Host-drip";

/// HTML as it stands here, and between it what is in brackets as text.
macro_rules! put {
    ($page:expr;) => {};
    ($page:expr; $html:literal $($rest:tt)*) => {{ $page.html($html); put!($page; $($rest)*); }};
    ($page:expr; ($text:expr) $($rest:tt)*) => {{ $page.text($text); put!($page; $($rest)*); }};
}

mod pages;
#[cfg(test)]
mod tests;
mod words;

/// HTML. What isn't written here in the code is text.
pub(crate) struct Page(String);

impl Page {
    fn html(&mut self, html: &'static str) {
        self.0.push_str(html);
    }

    pub(crate) fn text(&mut self, text: impl Display) {
        let _ = write!(Escaped(&mut self.0), "{text}");
    }

    /// Text that has names between backticks.
    pub(crate) fn said(&mut self, text: &str) {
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
#[derive(Clone)]
pub(crate) struct Here {
    pub(crate) name: String,
    pub(crate) secret: String,
}

impl Here {
    /// What a form has to bring along. A foreign page can't know it, and nobody can work out the cookie from it.
    pub(crate) fn token(&self) -> String {
        sha256(format!("drip form\n{}", self.secret).as_bytes()).to_string()
    }
}

/// Forms, strict: one value per name, and only UTF-8 text.
pub(crate) type Form = BTreeMap<String, String>;

pub(crate) fn fields(body: &[u8]) -> Option<Form> {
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

fn same(a: &Name, b: &Name) -> bool {
    a.0.iter()
        .zip(b.0.iter())
        .fold(0u8, |all, (a, b)| all | (a ^ b))
        == 0
}

#[derive(Default)]
struct Tries {
    used: Mutex<usize>,
    free: Condvar,
}

struct TrySlot(Arc<Tries>);

impl Drop for TrySlot {
    fn drop(&mut self) {
        let mut used = self
            .0
            .used
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        *used = used.saturating_sub(1);
        self.0.free.notify_one();
    }
}

impl Tries {
    fn enter(self: &Arc<Self>) -> Option<TrySlot> {
        let mut used = self.used.lock().unwrap_or_else(|error| error.into_inner());
        if *used >= TRIES {
            return None;
        }
        *used += 1;
        Some(TrySlot(self.clone()))
    }
}

/// One server's dashboard state.
#[derive(Clone)]
pub(crate) struct Dashboard {
    logins: Logins,
    own: Own,
    core: Arc<Core>,
    tries: Arc<Tries>,
    stop_own: Own,
    switch_own: Own,
    setup: Setup,
}

impl Dashboard {
    /// The HTTP response for one dashboard request.
    pub(crate) fn handle(&self, request: &Request) -> Response {
        let path: Vec<&str> = request.path.iter().skip(2).map(String::as_str).collect();
        let gets = request.method == "GET";
        if path == ["style"] && gets {
            let mut response = Response::new(200, "text/css; charset=utf-8", STYLE);
            response
                .headers
                .push(("Cache-Control".into(), "no-cache".into()));
            return response;
        }
        let foreign = request
            .header("Sec-Fetch-Site")
            .is_some_and(|site| site != "same-origin");
        if !gets && (request.method != "POST" || foreign) {
            return self.error_page(
                None,
                None,
                403,
                "This didn't come from a page of this server",
            );
        }
        if path == ["login"] && !gets {
            if request.body.len() > MAX_FORM {
                return self.error_page(None, None, 413, "It's too large");
            }
            let Some(form) = fields(&request.body) else {
                return self.error_page(None, None, 400, BAD_REQUEST);
            };
            return self.log_in(request, &form);
        }
        let (here, actor) = match self.session(request) {
            Ok(Some((here, actor))) => (here, actor),
            Ok(None) => {
                let app = path.first().filter(|it| is_app(it));
                let link = matches!(
                    request.header("Sec-Fetch-Site"),
                    Some("cross-site" | "same-site")
                );
                return login_page(app.copied().unwrap_or(""), link, None);
            }
            Err(why) => return self.storage_error(None, None, why),
        };
        let app = app_of(&path);
        let core = &*self.core;
        let apps: Vec<&str> = actor.apps.iter().map(String::as_str).collect();
        let channels: Vec<&str> = actor.channels.iter().map(String::as_str).collect();
        let context = match core.context(&actor.name, &apps, &channels, &actor.actions) {
            Ok(context) => context,
            Err(why) => {
                let Stop(status, why) = Stop::from(why);
                return self.error_page(Some(&here), app, status, &why);
            }
        };
        if !gets {
            if request.body.len() > MAX_FORM {
                return self.error_page(Some(&here), app_of(&path), 413, "It's too large");
            }
            let Some(form) = fields(&request.body) else {
                return self.error_page(Some(&here), app_of(&path), 400, BAD_REQUEST);
            };
            let given = form.get("token").and_then(|it| Name::read(it));
            let right = Name::read(&here.token());
            if !given.zip(right).is_some_and(|(a, b)| same(&a, &b)) {
                return self.error_page(
                    Some(&here),
                    app_of(&path),
                    403,
                    "The page that asked for this isn't from your login. Open it again",
                );
            }
            if path.as_slice() == ["logout"] {
                if let Err(why) = self.end_session(&here.secret) {
                    return self.storage_error(Some(&here), None, why);
                }
                let gone = cookie_for("", 0);
                return go("/ext/dashboard", Some(&gone));
            }
            let result = match path.as_slice() {
                [app, "ask"] => pages::before(self, &here, &context, app, &form),
                [app, "do"] => pages::change(self, &here, &context, app, &form),
                _ => Err(Stop(404, "There is nothing here".into())),
            };
            return match result {
                Ok(response) => response,
                Err(Stop(status, why)) => self.error_page(Some(&here), app_of(&path), status, &why),
            };
        }
        let up_to = |text: &str| {
            text.parse::<u64>()
                .map_err(|_| Trouble::Missing("There is nothing here".into()))
        };
        let result = self.page(&here, &context, &path, up_to);
        match result {
            Ok(body) => page(200, body),
            Err(Stop(status, why)) => self.error_page(Some(&here), app, status, &why),
        }
    }

    fn page(
        &self,
        here: &Here,
        context: &Context<'_>,
        path: &[&str],
        up_to: impl Fn(&str) -> Result<u64, Trouble>,
    ) -> Result<String, Stop> {
        if path.first().is_some_and(|first| !is_app(first)) {
            return Err(Stop(404, "There is nothing here".into()));
        }
        match path {
            [] => pages::apps(here, context),
            [app] => pages::app(self, here, context, app),
            [app, "releases"] => pages::releases(self, here, context, app, u64::MAX),
            [app, "releases", last] => {
                pages::releases(self, here, context, app, up_to(last).map_err(Stop::from)?)
            }
            [app, "changes"] => pages::changes(self, here, context, app, u64::MAX),
            [app, "changes", last] => {
                pages::changes(self, here, context, app, up_to(last).map_err(Stop::from)?)
            }
            [app, "counts"] => {
                if !self.setup.marked("counts") {
                    return Err(Stop(404, "There is nothing here".into()));
                }
                pages::counts(self, here, context, app)
            }
            [app, "switches"] => {
                if !self.setup.marked("switches") {
                    return Err(Stop(404, "There is nothing here".into()));
                }
                pages::switches(self, here, context, app, 0)
            }
            [app, "switches", skip] => {
                if !self.setup.marked("switches") {
                    return Err(Stop(404, "There is nothing here".into()));
                }
                let skip = skip
                    .parse()
                    .map_err(|_| Stop(404, "There is nothing here".into()))?;
                pages::switches(self, here, context, app, skip)
            }
            _ => Err(Stop(404, "There is nothing here".into())),
        }
    }

    fn session(&self, request: &Request) -> io::Result<Option<(Here, Actor)>> {
        let Some(secret) = cookie_value(request) else {
            return Ok(None);
        };
        session_for(
            &self.own,
            &self.logins,
            self.setup.has_outside_auth(),
            self.core.now(),
            &secret,
        )
    }

    fn end_session(&self, secret: &str) -> io::Result<()> {
        if Name::read(secret).is_none() {
            return Ok(());
        }
        self.own.remove(&session_path(secret))
    }

    fn begin_session(&self, name: &str, login_hash: &Name) -> io::Result<String> {
        let now = self.core.now();
        self.forget_old(now)?;
        let secret = crate::random()?;
        let until = now.saturating_add(SESSION_SECS);
        let text = format!("{name} {login_hash} {until}\n");
        let path = session_path(&secret);
        if !self.own.create(&path, text.as_bytes())? {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        Ok(secret)
    }

    fn begin_outside_session(&self, actor: &Actor) -> io::Result<String> {
        let raw_name = actor
            .name
            .strip_prefix("outside:")
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "outside login name"))?;
        let now = self.core.now();
        self.forget_old(now)?;
        let secret = crate::random()?;
        let until = now.saturating_add(SESSION_SECS);
        let map = BTreeMap::from([
            ("name".to_string(), Json::Text(raw_name.to_string())),
            (
                "apps".to_string(),
                Json::Array(actor.apps.iter().cloned().map(Json::Text).collect()),
            ),
            (
                "channels".to_string(),
                Json::Array(actor.channels.iter().cloned().map(Json::Text).collect()),
            ),
            (
                "may".to_string(),
                Json::Array(
                    actor
                        .actions
                        .iter()
                        .map(|it| Json::Text(word_of(*it).to_string()))
                        .collect(),
                ),
            ),
            ("until".to_string(), Json::Number(until)),
        ]);
        let bytes =
            outside::json(map).map_err(|why| io::Error::new(io::ErrorKind::InvalidData, why))?;
        if bytes.len() > MAX_SESSION {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "the session is too large",
            ));
        }
        let path = session_path(&secret);
        if !self.own.create(&path, &bytes)? {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        Ok(secret)
    }

    fn forget_old(&self, now: u64) -> io::Result<()> {
        for name in self.own.list("sessions")? {
            let path = format!("sessions/{name}");
            let bytes = self.own.read(&path, MAX_SESSION)?;
            let keep = bytes
                .as_deref()
                .and_then(read_session)
                .is_some_and(|session| now < session.until());
            if !keep {
                self.own.remove(&path)?;
            }
        }
        Ok(())
    }

    fn log_in(&self, request: &Request, form: &Form) -> Response {
        let Some(login) = form.get("login") else {
            return self.error_page(None, None, 400, BAD_REQUEST);
        };
        let app = form.get("to").filter(|it| is_app(it));
        let app = app.map_or("", String::as_str);
        if request
            .header("Origin")
            .is_some_and(|it| it.starts_with("http://") && !crate::curl::local_origin(it))
        {
            return self.error_page(
                None,
                None,
                403,
                "This page came without HTTPS, so a login could be read on its way\n  Fix: open it with `https://`",
            );
        }
        let login = login.trim();
        let actor = self.logins.actor(login);
        let login_hash = login
            .split_once(':')
            .map(|(_, secret)| sha256(secret.as_bytes()));
        let begun = match (actor, login_hash) {
            (Some(actor), Some(hash)) => match self.begin_session(&actor.name, &hash) {
                Ok(secret) => Some((actor.name, secret)),
                Err(why) => return self.storage_error(None, None, why),
            },
            _ if !login.is_empty() => match self.setup.outside_actor(login) {
                Some(actor) => match self.begin_outside_session(&actor) {
                    Ok(secret) => Some((actor.name, secret)),
                    Err(why) => return self.storage_error(None, None, why),
                },
                None => None,
            },
            _ => None,
        };
        let Some((name, secret)) = begun else {
            let Some(_slot) = self.tries.enter() else {
                return self.error_page(
                    None,
                    None,
                    503,
                    "Too many wrong logins are here. A right one doesn't have to wait",
                );
            };
            thread::sleep(WRONG);
            return login_page(app, false, Some("This login isn't right"));
        };
        eprintln!("{name} logged in to the dashboard");
        let to = match app {
            "" => "/ext/dashboard".into(),
            app => format!("/ext/dashboard/{app}"),
        };
        let cookie = cookie_for(&secret, SESSION_SECS);
        go(&to, Some(&cookie))
    }

    pub(crate) fn storage_error(
        &self,
        here: Option<&Here>,
        app: Option<&str>,
        why: impl Display,
    ) -> Response {
        let mut message = String::new();
        let _ = write!(&mut message, "{why}");
        self.error_page(
            here,
            app,
            500,
            &format!("The server can't read its files: {}", message),
        )
    }

    pub(crate) fn error_page(
        &self,
        here: Option<&Here>,
        app: Option<&str>,
        status: u16,
        why: &str,
    ) -> Response {
        let title = match status {
            403 => "Nothing was done",
            404 => "There is nothing here",
            409 => "Somebody was faster",
            422 => "This can't be done",
            503 => "Not now",
            _ => "That didn't work",
        };
        let text = whole(title, here, |out| {
            put!(out; "<h1>" (title) "</h1>\n<p class=\"lines\">");
            out.said(why);
            out.html("</p>\n");
            if let (Some(app), true) = (app, status != 404) {
                put!(out; "<p><a href=\"/ext/dashboard/" (app) "\">Look at " (app) " again</a></p>\n");
            } else {
                out.html("<p><a href=\"/ext/dashboard\">All apps</a></p>\n");
            }
        });
        page(status, text)
    }

    /// Whether a part was installed, asked when a page is made.
    pub(crate) fn has(&self, part: &str) -> bool {
        self.setup.marked(part)
    }

    /// The counts of the running counts part, if it is installed.
    pub(crate) fn counts(&self) -> Option<Arc<Counts>> {
        self.has("counts")
            .then(|| self.setup.counts_with(None).ok())
            .flatten()
    }
}

fn app_of<'a>(path: &[&'a str]) -> Option<&'a str> {
    path.first().copied().filter(|it| is_app(it))
}

#[derive(Debug)]
pub(crate) struct Stop(pub u16, pub String);

impl Stop {
    pub(crate) fn new(status: u16, why: impl Into<String>) -> Self {
        Self(status, why.into())
    }
}

impl From<Trouble> for Stop {
    fn from(why: Trouble) -> Self {
        match why {
            Trouble::Denied => Stop(403, "Permission denied".into()),
            Trouble::Missing(why) => Stop(404, why),
            Trouble::Changed(why) => Stop(409, why),
            Trouble::Refused(why) => Stop(422, why),
            Trouble::Signature => Stop(401, "Permission denied".into()),
            Trouble::Damaged(why) => Stop(500, why),
            Trouble::Disk(error) if error.kind() == crate::bucket::AWAY => Stop(
                503,
                "The server can't reach its bucket, so nothing can be changed now".into(),
            ),
            Trouble::Disk(error) => Stop(
                500,
                format!("The server can't read its files: {}", error.kind()),
            ),
        }
    }
}

impl From<io::Error> for Stop {
    fn from(why: io::Error) -> Self {
        Stop::from(Trouble::Disk(why))
    }
}

impl From<String> for Stop {
    fn from(why: String) -> Self {
        Stop(422, why)
    }
}

impl From<crate::switches::Problem> for Stop {
    fn from(problem: crate::switches::Problem) -> Self {
        Stop(problem.status(), problem.message().to_string())
    }
}

pub(crate) fn cookie_value(request: &Request) -> Option<String> {
    let header = request.header("Cookie")?;
    for part in header.split(';').map(str::trim) {
        if let Some(value) = part
            .strip_prefix(COOKIE)
            .and_then(|it| it.strip_prefix('='))
            && !value.is_empty()
        {
            return Some(value.to_string());
        }
    }
    None
}

fn cookie_for(secret: &str, lasts: u64) -> String {
    format!("{COOKIE}={secret}; Path=/; HttpOnly; SameSite=Strict; Max-Age={lasts}; Secure")
}

enum Session {
    Local {
        name: String,
        hash: Name,
        until: u64,
    },
    Outside {
        actor: Actor,
        until: u64,
    },
}

impl Session {
    fn until(&self) -> u64 {
        match self {
            Session::Local { until, .. } | Session::Outside { until, .. } => *until,
        }
    }
}

/// Reads the one session file for a cookie secret and returns who it belongs to.
fn session_for(
    own: &Own,
    logins: &Logins,
    outside_enabled: bool,
    now: u64,
    secret: &str,
) -> io::Result<Option<(Here, Actor)>> {
    if Name::read(secret).is_none() {
        return Ok(None);
    }
    let Some(bytes) = own.read(&session_path(secret), MAX_SESSION)? else {
        return Ok(None);
    };
    let Some(session) = read_session(&bytes) else {
        return Ok(None);
    };
    if now >= session.until() {
        return Ok(None);
    }
    let (name, actor) = match session {
        Session::Local { name, hash, .. } => {
            let Some(actor) = logins.actor_by_hash(&name, &hash) else {
                return Ok(None);
            };
            (name, actor)
        }
        Session::Outside { actor, .. } => {
            if !outside_enabled {
                return Ok(None);
            }
            (actor.name.clone(), actor)
        }
    };
    Ok(Some((
        Here {
            name,
            secret: secret.to_string(),
        },
        actor,
    )))
}

fn session_path(secret: &str) -> String {
    format!("sessions/{}", sha256(secret.as_bytes()))
}

fn read_session(bytes: &[u8]) -> Option<Session> {
    if bytes.starts_with(b"{") {
        let Json::Object(mut map) = Json::read(bytes)? else {
            return None;
        };
        let Some(Json::Number(until)) = map.remove("until") else {
            return None;
        };
        let actor = outside_logins::actor_from(&map)?;
        return Some(Session::Outside { actor, until });
    }
    let text = std::str::from_utf8(bytes).ok()?.strip_suffix('\n')?;
    let mut words = text.split(' ');
    let name = words.next()?.to_string();
    let hash = Name::read(words.next()?)?;
    let until = words.next()?.parse().ok()?;
    if name.is_empty() || words.next().is_some() {
        return None;
    }
    Some(Session::Local { name, hash, until })
}

pub(crate) fn secure(response: &mut Response) {
    response
        .headers
        .push(("Content-Security-Policy".into(), CSP.into()));
    response
        .headers
        .push(("X-Frame-Options".into(), "DENY".into()));
    response
        .headers
        .push(("Referrer-Policy".into(), "same-origin".into()));
    response
        .headers
        .push(("Cross-Origin-Opener-Policy".into(), "same-origin".into()));
    response
        .headers
        .push(("Cross-Origin-Resource-Policy".into(), "same-origin".into()));
}

pub(crate) fn page(status: u16, body: String) -> Response {
    let mut response = Response::new(status, "text/html; charset=utf-8", body);
    secure(&mut response);
    response
}

pub(crate) fn go(to: &str, cookie: Option<&str>) -> Response {
    let mut response = Response::new(303, "text/html; charset=utf-8", "");
    response.headers.push(("Location".into(), to.into()));
    if let Some(cookie) = cookie {
        response.headers.push(("Set-Cookie".into(), cookie.into()));
    }
    secure(&mut response);
    response
}

/// A whole page. `inside` writes what is in its middle.
pub(crate) fn whole(title: &str, here: Option<&Here>, inside: impl FnOnce(&mut Page)) -> String {
    let mut out = Page(String::new());
    put!(out; "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
        <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<title>" (title) " - Drip releases</title>\n\
        <link rel=\"stylesheet\" href=\"/ext/dashboard/style\">\n</head>\n<body>\n");
    if let Some(here) = here {
        put!(out; "<header>\n<a href=\"/ext/dashboard\">All apps</a>\n<form method=\"post\" action=\"/ext/dashboard/logout\">\
            <input type=\"hidden\" name=\"token\" value=\"" (here.token()) "\"><span class=\"soft\">" (&here.name)
            "</span><button>Log out</button></form>\n</header>\n");
    }
    out.html("<main>\n");
    inside(&mut out);
    out.html("</main>\n</body>\n</html>\n");
    out.0
}

pub(crate) fn login_page(app: &str, link: bool, wrong: Option<&'static str>) -> Response {
    let text = whole("Log in", None, |out| {
        out.html("<div class=\"card login\">\n<h1>Log in</h1>\n");
        if let Some(wrong) = wrong {
            put!(out; "<p class=\"bad\" role=\"alert\">" (wrong) "</p>\n");
        }
        put!(out; "<form class=\"ask\" method=\"post\" action=\"/ext/dashboard/login\">\n\
            <input type=\"hidden\" name=\"to\" value=\"" (app) "\">\n<label>Your login\
            <input type=\"password\" name=\"login\" autocomplete=\"current-password\" required autofocus></label>\n\
            <button class=\"main\">Log in</button>\n</form>\n\
            <p class=\"soft small\">Whoever runs the server makes one with <code>drip-server login</code></p>\n");
        if link {
            put!(out; "<p class=\"small\">You came from another site. If you are logged in already, <a href=\"/ext/dashboard");
            if !app.is_empty() {
                put!(out; "/" (app));
            }
            out.html("\">go on</a></p>\n");
        }
        out.html("</div>\n");
    });
    page(403, text)
}

/// Adds the dashboard pages at `/ext/dashboard`, and leads `/` there.
pub fn dashboard(builder: Builder, setup: &Setup) -> Result<Builder, String> {
    setup.mark("dashboard");
    let logins = Logins::open(&setup.settings.home)?;
    let dashboard = Dashboard {
        logins,
        own: setup.own("dashboard")?,
        core: setup.core(),
        tries: Arc::new(Tries::default()),
        stop_own: setup.own("stop_bad")?,
        switch_own: setup.own("switches")?,
        setup: setup.clone(),
    };
    let at_root = dashboard.clone();
    let inner = dashboard;
    Ok(builder
        .route("/", move |request, _| {
            if request.method == "GET" {
                Ok(go("/ext/dashboard", None))
            } else {
                Ok(at_root.error_page(
                    None,
                    None,
                    403,
                    "This didn't come from a page of this server",
                ))
            }
        })
        .route("/ext/dashboard", move |request, _| {
            Ok(inner.handle(&request))
        }))
}
