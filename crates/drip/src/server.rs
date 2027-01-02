//! The developer's side of the release server. `curl` asks it, as `openssl` signs and `git` fetches: a program of its own that every computer
//! has, which knows HTTPS. `docs/server.md` says what the server does.

use crate::guard::{Guard, read_guard};
use crate::release::{Result, one};
use drip_engine::release::{Key, Verify, sha256};
use drip_release::{Keys, SignerConfig, signed_by, verify};
use drip_server::curl::{Aside, basics, curl, is_address};
use drip_server_core::Json::{self, *};
use drip_server_core::{Command, Part, Rollout, State, hex, span};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

mod state;
pub use state::Book;
use state::Field;

/// The most bytes of an answer. Ten thousand releases fit.
const MOST: usize = 64 << 20;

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
                    let time = span(it.trim()).filter(|it| (1..=600).contains(it));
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
        }))
    }

    /// Whether `release/settings` names one, as far as that can be read.
    pub fn is_named(project: &Path) -> bool {
        Server::of(project, "").is_ok_and(|it| it.is_some())
    }

    pub fn with_keys(self, keys: Keys) -> Server {
        Server { keys, ..self }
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

    fn switch_post(&self, body: &str) -> Result<Vec<u8>, No> {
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
        })
    }

    /// Changes one switch through the `switches` part.
    pub fn switch_change(&self, body: &str) -> Result<(), No> {
        self.switch_post(body).map(|_| ())
    }

    /// A switch change that only answers with the listing it would leave.
    pub fn switch_try(&self, body: &str) -> Result<String, No> {
        let bytes = self.switch_post(body)?;
        String::from_utf8(bytes).map_err(|_| No {
            status: Some(200),
            why: format!("{} sent an unreadable switch list", self.address),
        })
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
        fields.insert("before".into(), before.map_or(Null, Number));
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

    fn wire_command(command: &Command) -> (&'static str, BTreeMap<String, Json>, Right) {
        let rollout = |rollout: &Rollout| rollout.encode();
        let mut fields = BTreeMap::new();
        let (name, right) = match command {
            Command::Create => ("create", Right::new("create a channel", "Create")),
            Command::Give {
                release,
                rollout: given,
            } => {
                fields.insert("release".into(), Number(*release));
                fields.insert("rollout".into(), Text(rollout(given)));
                ("give", Right::new("give a release to a channel", "Give"))
            }
            Command::Share(given) => {
                fields.insert("rollout".into(), Text(rollout(given)));
                ("share", Right::new("change a share", "Share"))
            }
            Command::Defaults(given) => {
                fields.insert("rollout".into(), Text(rollout(given)));
                (
                    "defaults",
                    Right::new("change where new releases go", "Defaults"),
                )
            }
            Command::Stop => ("stop", Right::new("stop a release", "Stop")),
            Command::Revert(release) => {
                fields.insert("release".into(), Number(*release));
                ("revert", Right::new("take back a release", "Revert"))
            }
            Command::Cancel => (
                "cancel",
                Right::new("take back a waiting release", "Cancel"),
            ),
            Command::Preview(ttl) => {
                fields.insert("seconds".into(), Number(*ttl));
                ("preview", Right::new("make or extend a preview", "Preview"))
            }
            Command::Expire => ("expire", Right::new("end a preview", "Preview")),
            Command::Advance => ("advance", Right::new("advance a due plan", "Advance")),
        };
        (name, fields, right)
    }

    fn change_request(
        &self,
        seen: u64,
        channel: &str,
        command: &Command,
        try_it: bool,
    ) -> Result<(Vec<u8>, Right), No> {
        let (name, mut fields, right) = Self::wire_command(command);
        fields.insert("seen".into(), Number(seen));
        fields.insert("channel".into(), Text(channel.into()));
        fields.insert("command".into(), Text(name.into()));
        if try_it {
            fields.insert("try".into(), Bool(true));
        }
        let body = Self::json_body(Object(fields));
        let path = format!("change/{}", self.app);
        let said = self
            .ask_v1(
                "POST",
                &path,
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
        Ok((said, right))
    }

    /// Changes something on the new server, if nobody has done so since `seen`.
    pub fn change(&self, seen: u64, channel: &str, command: &Command) -> Result<String, No> {
        let (said, _) = self.change_request(seen, channel, command, false)?;
        Ok(self.receipt(&said)?.late_text())
    }

    /// The state a change would leave, with the same checks and without writing it.
    pub fn try_change(&self, seen: u64, channel: &str, command: &Command) -> Result<State, No> {
        let (said, _) = self.change_request(seen, channel, command, true)?;
        let wrong = || No {
            status: Some(200),
            why: format!("{} sent an unreadable state", self.address),
        };
        let answer = Json::response(&said).ok_or_else(wrong)?;
        State::from_json(answer.field("state").ok_or_else(wrong)?).ok_or_else(wrong)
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
