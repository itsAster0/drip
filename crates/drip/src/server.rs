//! The developer's side of the release server. `curl` asks it, as `openssl` signs and `git` fetches: a program of its own that every computer
//! has, which knows HTTPS. `docs/server.md` says what the server does.

use crate::release::{Result, one};
use drip_engine::release::{Key, Name, Verify, sha256};
use drip_release::{Keys, SignKey, SignKind, SignerConfig, permission, signed_by, verify};
use drip_server::curl::{Aside, basics, curl, is_address};
use drip_server::{
    Book, Change, Part, Rollout, encode_release_preview, encode_release_with, hex, new_app,
    read_parts, shown_ask, shown_parts, span,
};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

/// The most bytes of an answer. Ten thousand releases fit.
const MOST: usize = 64 << 20;
/// How long one permission is used. The server takes it for longer.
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

    fn as_owner(&self) -> Result<String, No> {
        let login = self.login().ok_or_else(|| No {
            status: None,
            why: format!(
                "This needs a login of {}\n  Fix: put what `drip-server login` shows into the file `.keys/login`, or into `DRIP_LOGIN`",
                self.address
            ),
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

    fn ask(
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

    /// Everything that the server knows of this app, or `None` when it doesn't know the app. Its newest release has to be signed with a key
    /// from here, and that one vouches for all before it. So a server that somebody took over can leave out the newest, and invent nothing.
    pub fn book(&self, own: Option<&Key>) -> Result<Option<Book>, No> {
        let asked = self.ask(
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
        let book = Book::read(&bytes).filter(|it| it.state.app == self.app);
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

    pub fn counts(&self) -> Result<String> {
        let bytes = self.ask(
            "GET",
            &format!("api/{}/counts", self.app),
            Some(&self.as_developer()?),
            None,
        )?;
        let text = String::from_utf8(bytes)
            .ok()
            .filter(|s| !s.chars().any(|c| c.is_control() && c != '\n'));
        text.ok_or_else(|| one("The server sent an unreadable counts report".into()))
    }

    /// Adds this app with its public keys.
    pub fn add(&self, key: &Key, second: Vec<u8>) -> Result<(), No> {
        let change = new_app(&self.app, key.clone(), second).encode();
        let path = format!("api/{}", self.app);
        self.ask(
            "POST",
            &path,
            Some(&self.as_owner()?),
            Some(change.as_bytes()),
        )
        .map(|_| ())
    }

    /// Changes something, if nobody has done so since `seen`. Gives what is late, which is nearly always nothing.
    pub fn change(&self, seen: u64, change: &Change) -> Result<String, No> {
        let path = format!("api/{}/changes", self.app);
        let ask = shown_ask(seen, change);
        let said = self.ask("POST", &path, Some(&self.as_owner()?), Some(ask.as_bytes()))?;
        Ok(late(&said))
    }

    /// Which of these the server hasn't, or has damaged.
    pub fn lacks(&self, parts: &BTreeSet<Part>) -> Result<BTreeSet<Part>, No> {
        let path = format!("api/{}/lacks", self.app);
        let all: Vec<Part> = parts.iter().copied().collect();
        let mut lacks = BTreeSet::new();
        for some in all.chunks(2000) {
            let permission = self.as_developer()?;
            let said = self.ask(
                "POST",
                &path,
                Some(&permission),
                Some(shown_parts(some).as_bytes()),
            )?;
            lacks.extend(read_parts(&said).unwrap_or_default());
        }
        lacks.retain(|it| parts.contains(it));
        Ok(lacks)
    }

    pub fn put(&self, part: Part, bytes: &[u8]) -> Result<(), No> {
        let path = match part {
            Part::File(name) => format!("api/{}/files/{name}", self.app),
            Part::Paper(name) => format!("api/{}/papers/{name}", self.app),
        };
        self.ask("PUT", &path, Some(&self.as_developer()?), Some(bytes))
            .map(|_| ())
    }

    /// A part whose bytes are as its name says.
    pub fn get(&self, part: Part) -> Result<Vec<u8>, No> {
        let (name, bytes): (Name, _) = match part {
            Part::File(name) => (name, self.ask("GET", &format!("files/{name}"), None, None)?),
            Part::Paper(name) => {
                let path = format!("api/{}/papers/{name}", self.app);
                (
                    name,
                    self.ask("GET", &path, Some(&self.as_developer()?), None)?,
                )
            }
        };
        if sha256(&bytes) != name {
            return Err(No {
                status: Some(200),
                why: format!("{name} came from {} with wrong bytes", self.address),
            });
        }
        Ok(bytes)
    }

    /// Sends one release: first the parts that the server hasn't, then the slip, which is the one step that counts. Gives what is late.
    pub fn send(
        &self,
        parts: &BTreeMap<Part, Vec<u8>>,
        signed: &[u8],
        rollout: Option<&Rollout>,
    ) -> Result<String, No> {
        for part in self.lacks(&parts.keys().copied().collect())? {
            self.put(part, &parts[&part])?;
        }
        if let Some(rollout) = rollout {
            let path = format!("api/{}/releases/with", self.app);
            let body = encode_release_with(rollout, signed);
            self.ask("POST", &path, Some(&self.as_owner()?), Some(&body))
                .map(|it| late(&it))
        } else {
            let path = format!("api/{}/releases", self.app);
            self.ask("POST", &path, None, Some(signed))
                .map(|it| late(&it))
        }
    }

    /// Sends a preview release and creates or extends its `preview/<slug>` channel for `ttl` seconds.
    pub fn send_preview(
        &self,
        parts: &BTreeMap<Part, Vec<u8>>,
        signed: &[u8],
        ttl: u64,
    ) -> Result<String, No> {
        for part in self.lacks(&parts.keys().copied().collect())? {
            self.put(part, &parts[&part])?;
        }
        let path = format!("api/{}/releases/preview", self.app);
        let body = encode_release_preview(ttl, signed);
        self.ask("POST", &path, Some(&self.as_owner()?), Some(&body))
            .map(|it| late(&it))
    }
}

fn late(said: &[u8]) -> String {
    match String::from_utf8_lossy(said).trim() {
        "" => String::new(),
        why => format!("The server has it, and phones get it as soon as it can: {why}\n"),
    }
}
