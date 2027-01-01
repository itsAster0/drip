//! The developer's side of the release server. `curl` asks it, as `openssl` signs and `git` fetches: a program of its own that every computer
//! has, which knows HTTPS. `docs/server.md` says what the server does.

use crate::release::{Result, one};
use drip_engine::release::{Key, Name, Rule, Verify, sha256};
use drip_release::{Keys, SignKey, SignKind, SignerConfig, permission, signed_by, verify};
use drip_server::curl::{Aside, basics, curl, is_address};
use drip_server::{Change, Guard, Part, Rollout, hex, read_guard, shown_ask};
use drip_server_core::Json::{self, *};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

mod state;
pub use state::Book;
use state::Field;

/// The most bytes of an answer. Ten thousand releases fit.
const MOST: usize = 64 << 20;
/// How long one permission is used. The old server takes it for longer.
const PERMITTED: u64 = 4 * 60;

/// Why the server gave nothing.
pub struct No {
    /// `None` when it can't be reached.
    pub status: Option<u16>,
    pub why: String,
}

impl From<No> for Vec<String> {
    fn from(no: No) -> Self {
        one(no.why)
    }
}

/// What the new server says after a write.
pub struct Receipt {
    pub seen: u64,
    pub late: bool,
}

/// The stopping rule of one channel, as the `stop_bad` part keeps it.
#[derive(Clone, Debug)]
pub struct StopBad {
    pub seen: u64,
    pub rule: Option<Guard>,
    pub take_back: bool,
}

/// One entry from the change log, as the new server gives it.
#[derive(Clone, Debug)]
pub struct ChangeItem {
    pub number: u64,
    pub at: u64,
    pub by: String,
    pub reason: String,
    pub channel: Option<String>,
    pub release: Option<u64>,
    pub kind: String,
}

impl Receipt {
    pub fn late_text(&self) -> String {
        if self.late {
            "The server has it, and phones get it as soon as it can\n".into()
        } else {
            String::new()
        }
    }
}

#[derive(Clone, Copy)]
struct Right {
    phrase: &'static str,
    action: &'static str,
}

impl Right {
    const fn new(phrase: &'static str, action: &'static str) -> Self {
        Right { phrase, action }
    }
    const fn read() -> Self {
        Self::new("see the releases", "State")
    }
    const fn parts() -> Self {
        Self::new("read or check parts", "Parts")
    }
    const fn put() -> Self {
        Self::new("send parts", "Put")
    }
    const fn register() -> Self {
        Self::new("add an app", "Register")
    }
    const fn release() -> Self {
        Self::new("send a release", "Release")
    }
    const fn preview_release() -> Self {
        Self::new("send a preview release", "Release and Preview")
    }
}

pub struct Server {
    pub address: String,
    app: String,
    project: PathBuf,
    keys: Keys,
    /// How many seconds one request may take.
    wait: u64,
    /// The file of the second key, when the first one is so new that the server doesn't know it.
    second: Option<PathBuf>,
    /// Whether the second key signs permissions (either from a file or `--sign-second-cmd`).
    use_second: bool,
    /// The first public key phones already have, if known from `release/sent`.
    known_first: Option<Vec<u8>>,
    /// The last permission, with its end.
    permission: RefCell<Option<(u64, String)>>,
}

impl Server {
    /// The one in `release/settings`, if there is one.
    pub fn of(project: &Path, app: &str) -> Result<Option<Server>> {
        let path = project.join("release/settings");
        if !path.exists() {
            return Ok(None);
        }
        let text = String::from_utf8_lossy(&crate::release::read(&path)?).into_owned();
        let (mut address, mut wait) = (None, 60);
        for (at, line) in text.lines().map(str::trim).enumerate() {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let wrong = |why: String| one(format!("{}:{}: {why}", path.display(), at + 1));
            match line.split_once(' ') {
                Some(("server", it)) => {
                    address = Some(is_address("server", it.trim()).map_err(wrong)?)
                }
                Some(("wait", it)) => {
                    let time = drip_server::span(it.trim()).filter(|it| (1..=600).contains(it));
                    wait = time.ok_or_else(|| {
                        wrong(format!("`wait` is a time from 1s to 10m, not `{it}`"))
                    })?;
                }
                _ => return Err(wrong(format!("There is no setting `{line}`"))),
            }
        }
        let signer = SignerConfig::from_env().map_err(one)?;
        Ok(address.map(|address| Server {
            address,
            app: app.into(),
            project: project.into(),
            keys: Keys::new(project).with_signer(signer),
            wait,
            second: None,
            use_second: false,
            known_first: None,
            permission: RefCell::default(),
        }))
    }

    /// Whether `release/settings` names one, as far as that can be read.
    pub fn is_named(project: &Path) -> bool {
        Server::of(project, "").is_ok_and(|it| it.is_some())
    }

    pub fn with(self, second: Option<&Path>, use_second: bool) -> Server {
        Server {
            second: second.map(Path::to_path_buf),
            use_second,
            ..self
        }
    }

    pub fn with_keys(self, keys: Keys) -> Server {
        Server { keys, ..self }
    }

    pub fn with_known_first(self, known_first: Option<Vec<u8>>) -> Server {
        Server {
            known_first,
            ..self
        }
    }

    pub(crate) fn keys(&self) -> &Keys {
        &self.keys
    }

    /// The login of whoever may change channels. It lies where the keys do, and never in git.
    fn login(&self) -> Option<String> {
        let kept = || fs::read_to_string(self.project.join(".keys/login")).ok();
        let login = std::env::var("DRIP_LOGIN").ok().or_else(kept)?;
        let login = login.trim().to_string();
        (!login.is_empty()).then_some(login)
    }

    pub fn has_login(&self) -> bool {
        self.login().is_some()
    }

    pub fn login_needed(&self) -> String {
        format!(
            "This needs a login of {}\n  Fix: ask whoever runs it for a login, and put it into the file `.keys/login`, or into `DRIP_LOGIN`",
            self.address
        )
    }

    /// The token for the new server, checked before it goes anywhere.
    fn token(&self) -> std::result::Result<String, No> {
        let Some(token) = self.login() else {
            return Err(No {
                status: None,
                why: self.login_needed(),
            });
        };
        if token.len() > 4096 || token.chars().any(char::is_control) {
            return Err(No {
                status: None,
                why: format!(
                    "The login for {} has a control character or is more than 4096 bytes\n  Fix: put the token into the file `.keys/login`, or into `DRIP_LOGIN`",
                    self.address
                ),
            });
        }
        Ok(token)
    }

    /// Says early how to get a login, before anything is built or signed.
    pub fn need_login(&self) -> std::result::Result<(), No> {
        self.token().map(|_| ())
    }

    fn as_owner(&self) -> Result<String, No> {
        let login = self.login().ok_or_else(|| No {
            status: None,
            why: self.login_needed(),
        })?;
        Ok(format!("Drip-Login {login}"))
    }

    /// The login or the key of the app is enough to see its releases, and to send parts of one.
    /// Prefers `.keys/login` / `DRIP_LOGIN` when present so signing keys are asked as rarely as possible.
    fn as_developer(&self) -> Result<String, No> {
        if self.has_login() {
            return self.as_owner();
        }
        let keys = self.keys();
        if !self.use_second && !keys.can_sign_first() {
            return Err(No {
                status: None,
                why: format!(
                    "Neither the key of the app nor a login is here, so {} says nothing\n  Fix: get `.keys/release.pem` from whoever has it, or set `DRIP_SIGN_CMD`",
                    self.address
                ),
            });
        }
        let now = crate::release::now();
        let mut last = self.permission.borrow_mut();
        if let Some((until, given)) = &*last
            && *until > now + 60
        {
            return Ok(given.clone());
        }
        let until = now + PERMITTED;
        let text = permission(&self.app, until);
        let (sign_key, expected) = if self.use_second {
            (
                SignKey::Second,
                keys.second_public()
                    .map_err(|why| No { status: None, why })?,
            )
        } else {
            let public = match &self.known_first {
                Some(public) => public.clone(),
                None => keys
                    .first_public()
                    .map_err(|why| No { status: None, why })?,
            };
            (SignKey::First, public)
        };
        let signed = keys.signed_for(
            SignKind::Permission,
            &self.app,
            sign_key,
            self.second.as_deref(),
            &expected,
            text.as_bytes(),
        );
        let signed = signed.map_err(|why| No { status: None, why })?;
        // The length of the signature comes first.
        let given = format!(
            "Drip-Key {until}.{}",
            hex(&signed[4..signed.len() - text.len()])
        );
        *last = Some((until, given.clone()));
        Ok(given)
    }

    /// A request to the old server, for the commands that stay there for now.
    fn ask_old(
        &self,
        method: &str,
        path: &str,
        permission: Option<&str>,
        body: Option<&[u8]>,
    ) -> Result<Vec<u8>, No> {
        let unreached = |why: &str| No {
            status: None,
            why: format!("{} can't be reached: {why}", self.address),
        };
        let mut config = format!(
            "{}url = \"{}/{path}\"\nrequest = \"{method}\"\nmax-filesize = {MOST}\n",
            basics(&self.address, self.wait),
            self.address,
        );
        if let Some(permission) = permission {
            let plain = |c: char| c.is_ascii_alphanumeric() || " .:-_".contains(c);
            if !permission.chars().all(plain) {
                return Err(No {
                    status: None,
                    why: "The login isn't one that `drip-server login` showed".into(),
                });
            }
            config += &format!("header = \"Authorization: {permission}\"\n");
        }
        let aside;
        if let Some(body) = body {
            let failed = |error: std::io::Error| unreached(&error.to_string());
            aside = Aside::new().map_err(failed)?;
            config += &aside.body(body).map_err(failed)?;
        }
        let (status, body) = curl(&config, MOST).map_err(|broken| unreached(&broken.why))?;
        if status == 200 {
            return Ok(body);
        }
        let mut why = String::from_utf8_lossy(&body).trim().to_string();
        // A page of something else that is in front of it.
        if why.is_empty() || why.len() > 2000 || why.starts_with('<') {
            why = format!("{} answers with {status}", self.address);
        }
        Err(No {
            status: Some(status),
            why,
        })
    }

    fn config_string(text: &str) -> String {
        let mut out = String::new();
        for c in text.chars() {
            match c {
                '\\' => out += "\\\\",
                '"' => out += "\\\"",
                other => out.push(other),
            }
        }
        out
    }

    /// Doubles the quotes and backslashes of a value that goes into a header line of `curl`.
    fn header_value(text: &str) -> String {
        Self::config_string(text)
    }

    fn explain(&self, status: u16, server_why: Option<String>, right: Right) -> String {
        match status {
            401 => format!(
                "This login isn't right\n  Fix: put the login of {} into the file `.keys/login`, or into `DRIP_LOGIN`, and try again",
                self.address
            ),
            403 => format!(
                "The login can't {} on {}: the `{}` right is missing or not for this app and channel\n  Fix: ask whoever runs {} for a login with that right",
                right.phrase, self.address, right.action, self.address
            ),
            409 => server_why.unwrap_or_else(|| "The app has changed. Look again".into()),
            503 => server_why.unwrap_or_else(|| {
                format!("{} is busy\n  Fix: try again in a moment", self.address)
            }),
            _ => server_why.unwrap_or_else(|| format!("{} answers with {status}", self.address)),
        }
    }

    fn server_why(body: &[u8]) -> Option<String> {
        let Json::Object(fields) = Json::response(body)? else {
            return None;
        };
        for key in ["why", "error"] {
            if let Some(Text(text)) = fields.get(key)
                && !text.is_empty()
            {
                return Some(text.clone());
            }
        }
        None
    }

    /// One request to the seven operations under `/v1`.
    fn ask_v1(
        &self,
        method: &str,
        path: &str,
        content_type: Option<&str>,
        extra: &[(&str, &str)],
        body: Option<&[u8]>,
        right: Right,
    ) -> std::result::Result<Vec<u8>, No> {
        self.ask_http(
            &format!("v1/{path}"),
            method,
            content_type,
            extra,
            body,
            right,
        )
    }

    /// One request to a server part under `/ext`.
    fn ask_ext(
        &self,
        method: &str,
        path: &str,
        content_type: Option<&str>,
        body: Option<&[u8]>,
        right: Right,
    ) -> std::result::Result<Vec<u8>, No> {
        self.ask_http(
            &format!("ext/{path}"),
            method,
            content_type,
            &[],
            body,
            right,
        )
    }

    fn ask_http(
        &self,
        path: &str,
        method: &str,
        content_type: Option<&str>,
        extra: &[(&str, &str)],
        body: Option<&[u8]>,
        right: Right,
    ) -> std::result::Result<Vec<u8>, No> {
        let token = self.token()?;
        let unreached = |why: &str| No {
            status: None,
            why: format!("{} can't be reached: {why}", self.address),
        };
        let mut config = format!(
            "{}url = \"{}/{path}\"\nrequest = \"{method}\"\nmax-filesize = {MOST}\n",
            basics(&self.address, self.wait),
            self.address,
        );
        config += &format!(
            "header = \"Authorization: Bearer {}\"\n",
            Self::header_value(&token)
        );
        if let Some(kind) = content_type {
            config += &format!("header = \"Content-Type: {kind}\"\n");
        }
        for (name, value) in extra {
            if name.eq_ignore_ascii_case("authorization") || value.chars().any(char::is_control) {
                return Err(No {
                    status: None,
                    why: "A request header isn't one that can be sent".into(),
                });
            }
            config += &format!("header = \"{}: {}\"\n", name, Self::header_value(value));
        }
        let aside;
        if let Some(body) = body {
            let failed = |error: std::io::Error| unreached(&error.to_string());
            aside = Aside::new().map_err(failed)?;
            config += &aside.body(body).map_err(failed)?;
        }
        let (status, body) = curl(&config, MOST).map_err(|broken| unreached(&broken.why))?;
        if status == 200 {
            return Ok(body);
        }
        let server_why = Self::server_why(&body);
        Err(No {
            status: Some(status),
            why: self.explain(status, server_why, right),
        })
    }

    fn json_body(value: Json) -> Vec<u8> {
        value.encode().expect("a small request")
    }

    fn receipt(&self, bytes: &[u8]) -> std::result::Result<Receipt, No> {
        let wrong = || No {
            status: Some(200),
            why: format!("{} gave something that isn't an answer", self.address),
        };
        let answer = Json::response(bytes).ok_or_else(wrong)?;
        let seen = answer.number("seen").ok_or_else(wrong)?;
        let late = match answer.field("late") {
            Some(Bool(late)) => *late,
            _ => return Err(wrong()),
        };
        Ok(Receipt { seen, late })
    }

    fn bad_book(&self) -> No {
        No {
            status: Some(200),
            why: format!(
                "{} gave something that isn't a list of releases",
                self.address
            ),
        }
    }

    /// Everything that the server knows of this app, or `None` when it doesn't know the app. Its newest release has to be signed with a key
    /// from here, and that one vouches for all before it. So a server that somebody took over can leave out the newest, and invent nothing.
    pub fn book(&self, own: Option<&Key>) -> std::result::Result<Option<Book>, No> {
        let asked = self.ask_v1(
            "GET",
            &format!("state/{}", self.app),
            None,
            &[],
            None,
            Right::read(),
        );
        let bytes = match asked {
            Err(no) if no.status == Some(404) => return Ok(None),
            asked => asked?,
        };
        let book = Book::read(&bytes, &self.app).ok_or_else(|| self.bad_book())?;
        let Some(newest) = &book.newest else {
            return Ok(Some(book));
        };
        let keys = self.keys();
        let mut firsts: Vec<Vec<u8>> = own.map(|it| it.public.clone()).into_iter().collect();
        if let Some(public) = keys.first_public_without_prompt().map_err(|why| No {
            status: Some(200),
            why,
        })? {
            firsts.push(public);
        }
        let second = keys.second_public().unwrap_or_default();
        let verify: Box<Verify> = Box::new(verify);
        let good = |first: &Vec<u8>| signed_by(newest, first, &second, &*verify).is_some();
        if !firsts.iter().any(good) {
            return Err(No {
                status: Some(200),
                why: format!(
                    "The newest release on {} isn't signed with a key that is here, so nothing of it is used\n  \
                     Fix: when somebody made a new key, get `.keys/release.pem` from them. Otherwise somebody has changed the server",
                    self.address
                ),
            });
        }
        Ok(Some(book))
    }

    /// The same read from the old server, while its commands stay there for now.
    pub fn old_book(&self, own: Option<&Key>) -> Result<Option<drip_server::Book>, No> {
        let asked = self.ask_old(
            "GET",
            &format!("api/{}", self.app),
            Some(&self.as_developer()?),
            None,
        );
        let bytes = match asked {
            Err(no) if no.status == Some(404) => return Ok(None),
            Err(mut no)
                if no.status == Some(401) && !self.has_login() && self.keys().can_sign_first() =>
            {
                no.why += "\n  Fix: when somebody made a new first key, get `.keys/release.pem` from them. When it was you, give the file of the second key: `drip release app.drip AndroidManifest.xml second.pem --send`";
                return Err(no);
            }
            asked => asked?,
        };
        let wrong = |why: String| No {
            status: Some(200),
            why,
        };
        let book = drip_server::Book::read(&bytes).filter(|it| it.state.app == self.app);
        let book = book.ok_or_else(|| {
            wrong(format!(
                "{} gave something that isn't a list of releases",
                self.address
            ))
        })?;
        let newest = book.entries().rev().find_map(|it| match it.change {
            Change::Release(it) => Some(it.signed),
            _ => None,
        });
        let Some(newest) = newest else {
            return Ok(Some(book));
        };
        let keys = self.keys();
        let mut firsts: Vec<Vec<u8>> = own.map(|it| it.public.clone()).into_iter().collect();
        if let Some(public) = keys.first_public_without_prompt().map_err(wrong)? {
            firsts.push(public);
        }
        let second = keys.second_public().unwrap_or_default();
        let verify: Box<Verify> = Box::new(verify);
        let good = |first: &Vec<u8>| signed_by(&newest, first, &second, &*verify).is_some();
        if !firsts.iter().any(good) {
            return Err(wrong(format!(
                "The newest release on {} isn't signed with a key that is here, so nothing of it is used\n  \
                 Fix: when somebody made a new key, get `.keys/release.pem` from them. Otherwise somebody has changed the server",
                self.address
            )));
        }
        Ok(Some(book))
    }

    /// The counts part's JSON report, as the server sent it.
    pub fn counts_json(&self) -> Result<String, No> {
        let bytes = self
            .ask_ext(
                "GET",
                &format!("counts/{}", self.app),
                None,
                None,
                Right::new("see the counts", "State"),
            )
            .map_err(|mut no| {
                if no.status == Some(404) {
                    no.why = format!("{} takes no counts", self.address);
                }
                no
            })?;
        String::from_utf8(bytes).map_err(|_| No {
            status: Some(200),
            why: format!("{} sent an unreadable counts report", self.address),
        })
    }

    fn read_stop_bad(&self, bytes: &[u8]) -> std::result::Result<StopBad, No> {
        let wrong = || No {
            status: Some(200),
            why: format!("{} gave something that isn't a stopping rule", self.address),
        };
        let Some(Json::Object(mut fields)) = Json::response(bytes) else {
            return Err(wrong());
        };
        let seen = match fields.remove("seen") {
            Some(Number(seen)) => seen,
            _ => return Err(wrong()),
        };
        let rule = match fields.remove("rule") {
            Some(Text(text)) => read_guard(&text).map_err(|why| No {
                status: Some(200),
                why,
            })?,
            _ => return Err(wrong()),
        };
        let take_back = match fields.remove("take_back") {
            Some(Bool(value)) => value,
            _ => return Err(wrong()),
        };
        if !matches!(fields.remove("who"), Some(Text(_))) {
            return Err(wrong());
        }
        if !matches!(fields.remove("when"), Some(Number(_))) {
            return Err(wrong());
        }
        if !matches!(fields.remove("reason"), Some(Text(_))) {
            return Err(wrong());
        }
        Ok(StopBad {
            seen,
            rule,
            take_back,
        })
    }

    /// The switch edit listing as JSON, or `None` when the server has no `switches` part.
    pub fn switch_edit(&self) -> Result<Option<String>, No> {
        let bytes = match self.ask_ext(
            "GET",
            &format!("switches/{}/edit", self.app),
            None,
            None,
            Right::new("see the switches", "State"),
        ) {
            Err(No {
                status: Some(404), ..
            }) => return Ok(None),
            other => other?,
        };
        let text = String::from_utf8(bytes).map_err(|_| No {
            status: Some(200),
            why: format!("{} sent an unreadable switch list", self.address),
        })?;
        Ok(Some(text))
    }

    /// Changes one switch through the `switches` part.
    pub fn switch_change(&self, body: &str) -> Result<(), No> {
        self.ask_ext(
            "POST",
            &format!("switches/{}/edit", self.app),
            Some("application/json"),
            Some(body.as_bytes()),
            Right::new("change a switch", "Share"),
        )
        .map_err(|mut no| {
            if no.status == Some(404) {
                no.why = format!("{} has no switches", self.address);
            }
            no
        })?;
        Ok(())
    }

    /// The stopping rule of a channel, or `None` when the server has no `stop_bad` part.
    pub fn stop_bad(&self, channel: &str) -> std::result::Result<Option<StopBad>, No> {
        let said = match self.ask_ext(
            "GET",
            &format!("stop_bad/{}/{}", self.app, channel),
            None,
            None,
            Right::new("see the stopping rule", "State"),
        ) {
            Err(No {
                status: Some(404), ..
            }) => return Ok(None),
            other => other?,
        };
        self.read_stop_bad(&said).map(Some)
    }

    /// Changes a channel's stopping rule at the revision it was read at.
    pub fn stop_bad_set(
        &self,
        channel: &str,
        seen: u64,
        rule: &str,
        take_back: bool,
        reason: Option<&str>,
    ) -> Result<StopBad, No> {
        let mut fields = BTreeMap::new();
        fields.insert("seen".into(), Number(seen));
        fields.insert("rule".into(), Text(rule.into()));
        fields.insert("take_back".into(), Bool(take_back));
        if let Some(reason) = reason {
            fields.insert("reason".into(), Text(reason.into()));
        }
        let body = Self::json_body(Object(fields));
        let right = if take_back {
            Right::new(
                "change the stopping rule and take releases back",
                "Stop and Revert",
            )
        } else {
            Right::new("change the stopping rule", "Stop")
        };
        let said = self
            .ask_ext(
                "POST",
                &format!("stop_bad/{}/{}", self.app, channel),
                Some("application/json"),
                Some(&body),
                right,
            )
            .map_err(|mut no| {
                if no.status == Some(404) {
                    no.why = format!("{} has no stopping rule for `{channel}`", self.address);
                }
                no
            })?;
        self.read_stop_bad(&said)
    }

    /// The newest committed changes, oldest entry in the page first as the server sends them.
    pub fn changes(&self, before: Option<u64>, limit: usize) -> Result<Vec<ChangeItem>, No> {
        let mut fields = BTreeMap::new();
        fields.insert("before".into(), before.map_or(Null, |it| Number(it)));
        fields.insert("limit".into(), Number(limit as u64));
        let body = Self::json_body(Object(fields));
        let said = self.ask_v1(
            "POST",
            &format!("events/{}", self.app),
            Some("application/json"),
            &[],
            Some(&body),
            Right::new("see what changed", "Events"),
        )?;
        let wrong = || No {
            status: Some(200),
            why: format!(
                "{} gave something that isn't a list of changes",
                self.address
            ),
        };
        let Some(Json::Object(mut answer)) = Json::response(&said) else {
            return Err(wrong());
        };
        let Some(Json::Array(items)) = answer.remove("items") else {
            return Err(wrong());
        };
        let mut all = Vec::with_capacity(items.len());
        for item in items {
            let number = item.number("number").ok_or_else(wrong)?;
            let at = item.number("at").ok_or_else(wrong)?;
            let by = item.string("by").ok_or_else(wrong)?.to_string();
            let reason = item.string("reason").ok_or_else(wrong)?.to_string();
            let kind = item.string("kind").ok_or_else(wrong)?.to_string();
            let channel = match item.field("channel") {
                Some(Null) => None,
                Some(Text(text)) => Some(text.clone()),
                _ => return Err(wrong()),
            };
            let release = match item.field("release") {
                Some(Null) => None,
                Some(Number(number)) => Some(*number),
                _ => return Err(wrong()),
            };
            all.push(ChangeItem {
                number,
                at,
                by,
                reason,
                channel,
                release,
                kind,
            });
        }
        if !answer.contains_key("next") {
            return Err(wrong());
        }
        Ok(all)
    }

    /// Adds this app with its public keys.
    pub fn add(&self, key: &Key, second: Vec<u8>) -> std::result::Result<Receipt, No> {
        let mut fields = BTreeMap::new();
        fields.insert("turn".into(), Number(key.turn.into()));
        fields.insert("first".into(), Text(hex(&key.public)));
        fields.insert("second".into(), Text(hex(&second)));
        let body = Self::json_body(Object(fields));
        let said = self.ask_v1(
            "POST",
            &format!("register/{}", self.app),
            Some("application/json"),
            &[],
            Some(&body),
            Right::register(),
        )?;
        self.receipt(&said)
    }

    fn wire_change(change: &Change) -> Option<(String, String, BTreeMap<String, Json>, Right)> {
        let rollout = |shares: &drip_server::Shares,
                       rule: &Rule,
                       hours: Option<drip_server::Hours>,
                       at: Option<u64>| {
            Rollout {
                shares: shares.clone(),
                rule: rule.clone(),
                hours,
                at,
            }
            .encode()
        };
        let mut fields = BTreeMap::new();
        let (channel, command, right) = match change {
            Change::Channel(name) => (
                name.clone(),
                "create".to_string(),
                Right::new("create a channel", "Create"),
            ),
            Change::Give {
                channel,
                release,
                shares,
                rule,
                hours,
                at,
            } => {
                fields.insert("release".into(), Number(*release));
                fields.insert("rollout".into(), Text(rollout(shares, rule, *hours, *at)));
                (
                    channel.clone(),
                    "give".to_string(),
                    Right::new("give a release to a channel", "Give"),
                )
            }
            Change::Share {
                channel,
                shares,
                rule,
                hours,
                at,
            } => {
                fields.insert("rollout".into(), Text(rollout(shares, rule, *hours, *at)));
                (
                    channel.clone(),
                    "share".to_string(),
                    Right::new("change a share", "Share"),
                )
            }
            Change::New {
                channel,
                shares,
                rule,
                hours,
            } => {
                fields.insert("rollout".into(), Text(rollout(shares, rule, *hours, None)));
                (
                    channel.clone(),
                    "defaults".to_string(),
                    Right::new("change where new releases go", "Defaults"),
                )
            }
            Change::Stop(name) => (
                name.clone(),
                "stop".to_string(),
                Right::new("stop a release", "Stop"),
            ),
            Change::Revert { channel, release } => {
                fields.insert("release".into(), Number(*release));
                (
                    channel.clone(),
                    "revert".to_string(),
                    Right::new("take back a release", "Revert"),
                )
            }
            Change::Cancel(name) => (
                name.clone(),
                "cancel".to_string(),
                Right::new("take back a waiting release", "Cancel"),
            ),
            Change::Preview { channel, ttl } => {
                fields.insert("seconds".into(), Number(*ttl));
                (
                    channel.clone(),
                    "preview".to_string(),
                    Right::new("make or extend a preview", "Preview"),
                )
            }
            Change::Expire(name) => (
                name.clone(),
                "expire".to_string(),
                Right::new("end a preview", "Preview"),
            ),
            _ => return None,
        };
        Some((channel, command, fields, right))
    }

    /// Changes something on the new server, if nobody has done so since `seen`.
    pub fn change(&self, seen: u64, change: &Change) -> Result<String, No> {
        let Some((channel, command, mut fields, right)) = Self::wire_change(change) else {
            return Err(No {
                status: None,
                why: "This change isn't one that the new server takes".into(),
            });
        };
        fields.insert("seen".into(), Number(seen));
        fields.insert("channel".into(), Text(channel));
        fields.insert("command".into(), Text(command));
        let body = Self::json_body(Object(fields));
        let said = self
            .ask_v1(
                "POST",
                &format!("change/{}", self.app),
                Some("application/json"),
                &[],
                Some(&body),
                right,
            )
            .map_err(|mut no| {
                if no.status == Some(409) {
                    no.why += "\n  Nothing was done. Run the command again to see what changed\n  Fix: look again, then try the same command";
                }
                no
            })?;
        Ok(self.receipt(&said)?.late_text())
    }

    /// The same change on the old server, for the flags that stay there for now.
    pub fn change_old(&self, seen: u64, change: &Change) -> Result<String, No> {
        let path = format!("api/{}/changes", self.app);
        let ask = shown_ask(seen, change);
        let said = self.ask_old("POST", &path, Some(&self.as_owner()?), Some(ask.as_bytes()))?;
        Ok(late(&said))
    }

    /// Which of these the new server hasn't, or has damaged.
    pub fn lacks(&self, parts: &BTreeSet<Part>) -> std::result::Result<BTreeSet<Part>, No> {
        let mut lacks = BTreeSet::new();
        let all: Vec<Part> = parts.iter().copied().collect();
        for chunk in all.chunks(64) {
            let names: Vec<Json> = chunk
                .iter()
                .map(|part| {
                    let (kind, name) = match part {
                        Part::File(name) => ("file", name),
                        Part::Paper(name) => ("paper", name),
                    };
                    Text(format!("{kind}/{name}"))
                })
                .collect();
            let mut fields = BTreeMap::new();
            fields.insert("missing".into(), Array(names));
            let body = Self::json_body(Object(fields));
            let said = self.ask_v1(
                "POST",
                &format!("parts/{}", self.app),
                Some("application/json"),
                &[],
                Some(&body),
                Right::parts(),
            )?;
            let answer = Json::response(&said).ok_or_else(|| self.bad_book())?;
            let Some(Array(missing)) = answer.field("missing") else {
                return Err(self.bad_book());
            };
            if missing.len() != chunk.len() {
                return Err(self.bad_book());
            }
            for (part, item) in chunk.iter().zip(missing) {
                if matches!(item, Bool(true)) {
                    lacks.insert(*part);
                }
            }
        }
        lacks.retain(|it| parts.contains(it));
        Ok(lacks)
    }

    pub fn put(&self, part: Part, bytes: &[u8]) -> std::result::Result<(), No> {
        let path = match part {
            Part::File(name) => format!("put/{}/file/{name}", self.app),
            Part::Paper(name) => format!("put/{}/paper/{name}", self.app),
        };
        self.ask_v1(
            "PUT",
            &path,
            Some("application/octet-stream"),
            &[],
            Some(bytes),
            Right::put(),
        )
        .map(|_| ())
    }

    /// A part whose bytes are as its name says.
    pub fn get(&self, part: Part) -> std::result::Result<Vec<u8>, No> {
        let (name, kind) = match part {
            Part::File(name) => (name, "file"),
            Part::Paper(name) => (name, "paper"),
        };
        let mut fields = BTreeMap::new();
        fields.insert("read".into(), Array(vec![Text(format!("{kind}/{name}"))]));
        let body = Self::json_body(Object(fields));
        let said = self.ask_v1(
            "POST",
            &format!("parts/{}", self.app),
            Some("application/json"),
            &[],
            Some(&body),
            Right::parts(),
        )?;
        let end = said.iter().position(|it| *it == b'\n').ok_or_else(|| No {
            status: Some(200),
            why: format!("{} gave something that isn't parts", self.address),
        })?;
        let lengths = Json::response(&said[..end]).ok_or_else(|| No {
            status: Some(200),
            why: format!("{} gave something that isn't parts", self.address),
        })?;
        let Json::Array(items) = lengths else {
            return Err(No {
                status: Some(200),
                why: format!("{} gave something that isn't parts", self.address),
            });
        };
        let Some(Number(length)) = items.first() else {
            return Err(No {
                status: Some(404),
                why: format!("{name} isn't on {}", self.address),
            });
        };
        let length = *length as usize;
        let bytes = &said[end + 1..];
        if bytes.len() != length || sha256(bytes) != name {
            return Err(No {
                status: Some(200),
                why: format!("{name} came from {} with wrong bytes", self.address),
            });
        }
        Ok(bytes.to_vec())
    }

    fn send_common(
        &self,
        seen: u64,
        parts: &BTreeMap<Part, Vec<u8>>,
        signed: &[u8],
        delivery: Option<&str>,
        right: Right,
    ) -> std::result::Result<Receipt, No> {
        for part in self.lacks(&parts.keys().copied().collect())? {
            self.put(part, &parts[&part])?;
        }
        let extra: Vec<(&str, &str)> = match delivery {
            Some(value) => vec![("Drip-Delivery", value)],
            None => vec![],
        };
        let said = self.ask_v1(
            "POST",
            &format!("release/{}/{seen}", self.app),
            Some("application/octet-stream"),
            &extra,
            Some(signed),
            right,
        )?;
        self.receipt(&said)
    }

    /// Sends one release: first the parts that the server hasn't, then the slip, which is the one step that counts.
    pub fn send(
        &self,
        seen: u64,
        parts: &BTreeMap<Part, Vec<u8>>,
        signed: &[u8],
        rollout: Option<&Rollout>,
    ) -> std::result::Result<Receipt, No> {
        let delivery = rollout.map(|rollout| {
            let mut fields = BTreeMap::new();
            fields.insert("rollout".into(), Text(rollout.encode()));
            String::from_utf8(Self::json_body(Object(fields))).expect("JSON is text")
        });
        self.send_common(seen, parts, signed, delivery.as_deref(), Right::release())
    }

    /// Sends a preview release and creates or extends its `preview/<slug>` channel for `ttl` seconds.
    pub fn send_preview(
        &self,
        seen: u64,
        parts: &BTreeMap<Part, Vec<u8>>,
        signed: &[u8],
        ttl: u64,
    ) -> std::result::Result<Receipt, No> {
        let mut fields = BTreeMap::new();
        fields.insert("preview".into(), Number(ttl));
        let delivery = String::from_utf8(Self::json_body(Object(fields))).expect("JSON is text");
        self.send_common(
            seen,
            parts,
            signed,
            Some(&delivery),
            Right::preview_release(),
        )
    }

    /// The status of a tester's page at the address that `drip preview` prints.
    pub fn preview_page(&self, app: &str, slug: &str) -> Option<u16> {
        let config = format!(
            "{}url = \"{}/ext/preview/{app}/{slug}\"\nrequest = \"GET\"\noutput = \"/dev/null\"\n",
            basics(&self.address, self.wait),
            self.address,
        );
        curl(&config, 0).ok().map(|(status, _)| status)
    }
}

fn late(said: &[u8]) -> String {
    match String::from_utf8_lossy(said).trim() {
        "" => String::new(),
        why => format!("The server has it, and phones get it as soon as it can: {why}\n"),
    }
}
