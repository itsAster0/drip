//! The developer's side of the release server. `curl` asks it, as `openssl` signs and `git` fetches: a program of its own that every computer
//! has, which knows HTTPS. `docs/server.md` says what the server does.

use crate::release::{Result, one};
use drip_engine::release::{Key, Name, Verify, sha256};
use drip_release::{Keys, permission, signed_by, verify};
use drip_server::{
    Book, Change, Part, hex, new_app, read_parts, shown_ask, shown_parts, shown_span, span,
};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, DirBuilder};
use std::io::Write;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::process::{self, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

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
    /// How many seconds one request may take.
    wait: u64,
    /// The file of the second key, when the first one is so new that the server doesn't know it.
    second: Option<PathBuf>,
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
                Some(("server", it)) => address = Some(is_address(it.trim()).map_err(wrong)?),
                Some(("wait", it)) => {
                    let time = span(it.trim()).filter(|it| (1..=600).contains(it));
                    wait = time.ok_or_else(|| {
                        wrong(format!("`wait` is a time from 1s to 10m, not `{it}`"))
                    })?;
                }
                _ => return Err(wrong(format!("There is no setting `{line}`"))),
            }
        }
        Ok(address.map(|address| Server {
            address,
            app: app.into(),
            project: project.into(),
            wait,
            second: None,
            permission: RefCell::default(),
        }))
    }

    pub fn with(self, second: Option<&Path>) -> Server {
        Server {
            second: second.map(Path::to_path_buf),
            ..self
        }
    }

    fn keys(&self) -> Keys {
        Keys::new(&self.project)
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

    /// The key of the app is enough to see its releases, and to send parts of one.
    fn as_developer(&self) -> Result<String, No> {
        let keys = self.keys();
        if !keys.has_first() {
            return self.as_owner().map_err(|_| No {
                status: None,
                why: format!(
                    "Neither the key of the app nor a login is here, so {} says nothing\n  Fix: get `.keys/release.pem` from whoever has it",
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
        let signed = keys.signed(self.second.as_deref(), text.as_bytes());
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
        let kind = self.address.split(':').next().unwrap_or("https");
        let mut config = format!(
            "url = \"{}/{path}\"\nrequest = \"{method}\"\nproto = \"={kind}\"\nmax-time = {}\nconnect-timeout = {}\n\
             max-filesize = {MOST}\nsilent\nshow-error\nheader = \"Expect:\"\nuser-agent = \"drip\"\nwrite-out = \"\\n%{{http_code}}\"\n",
            self.address,
            self.wait,
            self.wait.min(15),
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
        let kept;
        if let Some(body) = body {
            kept = Body::new(body).map_err(|error| unreached(&error.to_string()))?;
            config += &format!("data-binary = \"@{}\"\n", kept.0.join("body").display());
        }
        // The first argument keeps it from reading `~/.curlrc`. All others go over its input, because everybody on this computer can read
        // the arguments of a program.
        let child = Command::new("curl")
            .args(["-q", "--config", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn();
        let mut child =
            child.map_err(|error| unreached(&format!("`curl` can't be started: {error}")))?;
        let _ = child
            .stdin
            .take()
            .expect("it was asked for")
            .write_all(config.as_bytes());
        let out = child.wait_with_output();
        let mut out = out.map_err(|error| unreached(&error.to_string()))?;
        if !out.status.success() {
            let why = String::from_utf8_lossy(&out.stderr).trim().to_string();
            return Err(unreached(&why));
        }
        let end = out.stdout.iter().rposition(|it| *it == b'\n').unwrap_or(0);
        let status = String::from_utf8_lossy(&out.stdout[end..]).trim().parse();
        let status = status.map_err(|_| unreached("`curl` said something unknown"))?;
        out.stdout.truncate(end);
        if status == 200 {
            return Ok(out.stdout);
        }
        let mut why = String::from_utf8_lossy(&out.stdout).trim().to_string();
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
            Err(mut no) if no.status == Some(401) && self.keys().has_first() => {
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
        if keys.has_first() {
            firsts.push(keys.first_public().map_err(wrong)?);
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
    pub fn send(&self, parts: &BTreeMap<Part, Vec<u8>>, signed: &[u8]) -> Result<String, No> {
        for part in self.lacks(&parts.keys().copied().collect())? {
            self.put(part, &parts[&part])?;
        }
        let path = format!("api/{}/releases", self.app);
        self.ask("POST", &path, None, Some(signed))
            .map(|it| late(&it))
    }
}

fn late(said: &[u8]) -> String {
    match String::from_utf8_lossy(said).trim() {
        "" => String::new(),
        why => format!("The server has it, and phones get it as soon as it can: {why}\n"),
    }
}

/// `https`, or this very computer for tests.
fn is_address(text: &str) -> std::result::Result<String, String> {
    let text = text.trim_end_matches('/');
    let plain = |c: char| c.is_ascii_alphanumeric() || ".:/-_[]".contains(c);
    let host = |rest: &str| !rest.is_empty() && !rest.starts_with(['/', '-']);
    let far = text.strip_prefix("https://").is_some_and(host);
    let near = ["http://127.0.0.1", "http://localhost", "http://[::1]"];
    let near = near.iter().any(|it| {
        let rest = text.strip_prefix(it);
        rest.is_some_and(|it| it.is_empty() || it.starts_with([':', '/']))
    });
    if (far || near) && text.chars().all(plain) {
        return Ok(text.into());
    }
    Err(format!(
        "`server` is an address such as `https://releases.example.com`, not `{text}`"
    ))
}

/// What goes to the server, as a file that only this user can read, for as long as it takes.
struct Body(PathBuf);

impl Body {
    fn new(bytes: &[u8]) -> std::io::Result<Self> {
        static COUNT: AtomicU64 = AtomicU64::new(0);
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let folder = std::env::temp_dir().join(format!("drip-send-{}-{count}", process::id()));
        // One that is there already isn't ours.
        DirBuilder::new().mode(0o700).create(&folder)?;
        let body = Body(folder);
        fs::write(body.0.join("body"), bytes)?;
        Ok(body)
    }
}

impl Drop for Body {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// ``10% of the phones of `main`, 50% after 6h, 100% after 1d``
pub fn shown_shares(shares: &drip_server::Shares, channels: &[String]) -> String {
    let channels: Vec<String> = channels.iter().map(|it| format!("`{it}`")).collect();
    let channels = channels.join(" and ");
    let now = match shares.now {
        100 => format!("all phones of {channels}"),
        share => format!("{share}% of the phones of {channels}"),
    };
    let then = shares.then.iter();
    let then = then.map(|it| format!(", {}% after {}", it.share, shown_span(it.wait)));
    now + &then.collect::<String>()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_https_goes_far() {
        for good in [
            "https://releases.example.com",
            "https://example.com:8443/drip",
            "http://127.0.0.1:8087",
            "http://localhost",
        ] {
            assert_eq!(is_address(good).unwrap(), good);
        }
        assert_eq!(is_address("https://a.com/").unwrap(), "https://a.com");
        for bad in [
            "",
            "releases.example.com",
            "http://releases.example.com",
            "http://127.0.0.1.example.com",
            "http://localhost@a.com",
            "https://",
            "https://a.com\" --output x",
            "https://a.com?x",
            "file:///etc/passwd",
        ] {
            assert!(is_address(bad).is_err(), "{bad}");
        }
    }
}
