//! What whoever runs the server can set, and who may log in. Both are small files in its folder. `docs/server.md` has the table.

use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::net::SocketAddr;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::Duration;

use drip_engine::release::{Name, sha256};

use crate::curl::is_address;
use crate::state::{shown_span, span};
use crate::store::is_plain;

const SETTINGS: &str = "settings";
const LOGINS: &str = "logins";
/// A folder with a file for each browser that is logged in.
const SESSIONS: &str = "sessions";

/// The file that a new server begins with. All of it is what counts without the file too.
const FIRST: &str = "\
# What this server does. `docs/server.md` says more. A line without `#` counts, and what isn't here has the value that stands here.
# listen 127.0.0.1:8087
# store store
# bucket none
# region us-east-1
# call 20s
# calls 16
# connections 64
# checks 4
# head 10s
# body 60s
# look 60s
# log changes
# dashboard on
# session 7d
";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Log {
    Off,
    /// Changes, and what went wrong.
    Changes,
    /// Each request too, with its path and nothing about who asked.
    All,
}

#[derive(Clone, Debug)]
pub struct Settings {
    /// The folder of the server, with this file, the logins and the key of the bucket.
    pub home: PathBuf,
    pub listen: SocketAddr,
    /// The folder of the store.
    pub store: PathBuf,
    /// The address of a bucket that is the store, in place of the folder.
    pub bucket: Option<String>,
    /// What the bucket calls the place where it is. It's a part of each signature.
    pub region: String,
    /// How long one call to the bucket may take.
    pub call: Duration,
    /// The most calls to the bucket at once.
    pub calls: usize,
    /// The most requests at once.
    pub connections: usize,
    /// The most signatures that are checked at once. Each takes a process of `openssl`.
    pub checks: usize,
    /// How long the head of a request may take.
    pub head: Duration,
    /// How long the rest may take, in each direction.
    pub body: Duration,
    /// How often it looks for steps of plans, and mends what phones ask for.
    pub look: Duration,
    pub log: Log,
    /// Whether it has pages for a browser. Without them, no byte of them is given out.
    pub dashboard: bool,
    /// How long a login in a browser lasts.
    pub session: Duration,
}

impl Settings {
    pub fn new(home: &Path) -> Self {
        Settings {
            listen: SocketAddr::from(([127, 0, 0, 1], 8087)),
            home: home.into(),
            store: home.join("store"),
            bucket: None,
            region: "us-east-1".into(),
            call: Duration::from_secs(20),
            calls: 16,
            connections: 64,
            checks: 4,
            head: Duration::from_secs(10),
            body: Duration::from_secs(60),
            look: Duration::from_secs(60),
            log: Log::Changes,
            dashboard: true,
            session: Duration::from_secs(7 * 86_400),
        }
    }

    /// A folder without the file isn't one of a server. A wrong path would otherwise begin an empty one, and all phones would find nothing.
    pub fn read(home: &Path) -> Result<Self, String> {
        let path = home.join(SETTINGS);
        let text = fs::read_to_string(&path).map_err(|error| match error.kind() {
            ErrorKind::NotFound => format!(
                "{} isn't the folder of a server\n  Fix: `drip-server new {}` makes one",
                home.display(),
                home.display()
            ),
            _ => format!("{}: {error}", path.display()),
        })?;
        let mut all = Settings::new(home);
        for (at, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            all.set(line, home)
                .map_err(|why| format!("{}:{}: {why}", path.display(), at + 1))?;
        }
        Ok(all)
    }

    fn set(&mut self, line: &str, home: &Path) -> Result<(), String> {
        let (name, value) = line.split_once(' ').unwrap_or((line, ""));
        let value = value.trim();
        let count = |most: usize| {
            let count = value.parse().ok().filter(|it| (1..=most).contains(it));
            count.ok_or_else(|| format!("`{name}` is a number from 1 to {most}, not `{value}`"))
        };
        let time = |most: u64| {
            let time = span(value).filter(|it| (1..=most).contains(it));
            let time = time.map(Duration::from_secs);
            time.ok_or_else(|| {
                let most = shown_span(most);
                format!("`{name}` is a time from 1s to {most}, not `{value}`")
            })
        };
        match name {
            "listen" => {
                let listen = value.parse();
                self.listen = listen.map_err(|_| {
                    format!("`listen` is an address with a port, such as `127.0.0.1:8087`, not `{value}`")
                })?;
            }
            "store" if !value.is_empty() => self.store = home.join(value),
            "bucket" => {
                self.bucket = match value {
                    "none" => None,
                    _ => Some(is_address("bucket", value)?),
                }
            }
            "region" if is_plain(value) => self.region = value.into(),
            "call" => self.call = time(300)?,
            "calls" => self.calls = count(100)?,
            "connections" => self.connections = count(1000)?,
            "checks" => self.checks = count(64)?,
            "head" => self.head = time(60)?,
            "body" => self.body = time(600)?,
            "look" => self.look = time(3600)?,
            "log" => {
                self.log = match value {
                    "off" => Log::Off,
                    "changes" => Log::Changes,
                    "all" => Log::All,
                    _ => return Err(format!("`log` is `off`, `changes` or `all`, not `{value}`")),
                }
            }
            "dashboard" => {
                self.dashboard = match value {
                    "on" => true,
                    "off" => false,
                    _ => return Err(format!("`dashboard` is `on` or `off`, not `{value}`")),
                }
            }
            "session" => self.session = time(90 * 86_400)?,
            _ => return Err(format!("There is no setting `{line}`")),
        }
        Ok(())
    }
}

/// Makes the folder of a server, and never touches one that is there.
pub fn new(home: &Path) -> Result<(), String> {
    let path = home.join(SETTINGS);
    let made = fs::create_dir_all(home)
        .and_then(|()| OpenOptions::new().write(true).create_new(true).open(&path))
        .and_then(|mut file| file.write_all(FIRST.as_bytes()));
    made.map_err(|error| match error.kind() {
        ErrorKind::AlreadyExists => format!("{} is there already", path.display()),
        _ => format!("{}: {error}", path.display()),
    })
}

/// Who may change channels, shares and stops: a name, and the SHA-256 of a secret that this program made. A password that somebody thought
/// of would need a hash that is slow to try, and that needs a crate. This secret has 256 random bits, so nobody can try them however fast
/// the hash is.
pub struct Logins {
    path: PathBuf,
}

impl Logins {
    pub fn new(home: &Path) -> Self {
        Logins {
            path: home.join(LOGINS),
        }
    }

    fn read(&self) -> Result<Vec<(String, Name)>, String> {
        let text = match fs::read_to_string(&self.path) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(vec![]),
            text => text.map_err(|error| format!("{}: {error}", self.path.display()))?,
        };
        let line = |line: &str| {
            let (name, hash) = line.split_once(' ')?;
            Some((name.to_string(), Name::read(hash)?))
        };
        let all = text.lines().map(line).collect::<Option<_>>();
        all.ok_or_else(|| {
            format!(
                "{} isn't what `drip-server login` wrote",
                self.path.display()
            )
        })
    }

    fn write(&self, all: &[(String, Name)]) -> Result<(), String> {
        let lines: String = all
            .iter()
            .map(|it| format!("{} {}\n", it.0, it.1))
            .collect();
        let new = self.path.with_extension("new");
        let _ = fs::remove_file(&new);
        let mut options = OpenOptions::new();
        let file = options.write(true).create_new(true).mode(0o600).open(&new);
        let written = file.and_then(|mut file| {
            file.write_all(lines.as_bytes())?;
            file.sync_all()?;
            fs::rename(&new, &self.path)
        });
        written.map_err(|error| format!("{}: {error}", self.path.display()))
    }

    /// Makes a login, and gives it once. Nobody can read it again, only make another.
    pub fn add(&self, name: &str) -> Result<String, String> {
        if !is_plain(name) || name.len() > 40 {
            return Err(format!(
                "`{name}` can't be a name. It has up to 40 of a-z, A-Z, 0-9, `-`, `_` and `.`"
            ));
        }
        let mut all = self.read()?;
        if all.iter().any(|it| it.0 == name) {
            return Err(format!(
                "`{name}` has a login already\n  Fix: `drip-server logout` takes it away first"
            ));
        }
        let secret = crate::random().map_err(|error| format!("/dev/urandom: {error}"))?;
        all.push((name.into(), sha256(secret.as_bytes())));
        self.write(&all)?;
        Ok(format!("{name}:{secret}"))
    }

    pub fn remove(&self, name: &str) -> Result<(), String> {
        let mut all = self.read()?;
        let before = all.len();
        all.retain(|it| it.0 != name);
        if all.len() == before {
            return Err(format!("`{name}` has no login"));
        }
        self.write(&all)
    }

    /// Whose login this is. A wrong name takes as long as a wrong secret, and nobody hears which of them it was.
    pub fn whose(&self, login: &str) -> Result<Option<String>, String> {
        let (name, secret) = login.split_once(':').unwrap_or(("", login));
        let hash = sha256(secret.as_bytes());
        let mut found = None;
        for (known, right) in self.read()? {
            if same(right, hash) && known == name {
                found = Some(known);
            }
        }
        Ok(found)
    }
}

/// Takes as long wherever the two differ.
pub fn same(a: Name, b: Name) -> bool {
    a.0.iter().zip(b.0).fold(0, |all, (a, b)| all | (a ^ b)) == 0
}

/// The browsers that are logged in to the dashboard. Each has a secret of its own in a cookie, and here is a file with its SHA-256 as the
/// name. It holds whose login it was and until when it counts, so it goes on after a new start, and ends with the login.
pub struct Sessions {
    folder: PathBuf,
    logins: Logins,
}

impl Sessions {
    pub fn new(home: &Path) -> Self {
        Sessions {
            folder: home.join(SESSIONS),
            logins: Logins::new(home),
        }
    }

    fn path(&self, secret: &str) -> PathBuf {
        self.folder.join(sha256(secret.as_bytes()).to_string())
    }

    fn at(path: &Path, error: &io::Error) -> String {
        format!("{}: {error}", path.display())
    }

    /// Gives the secret for the cookie.
    pub fn begin(&self, name: &str, now: u64, lasts: Duration) -> Result<String, String> {
        let made = fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.folder);
        made.map_err(|error| Self::at(&self.folder, &error))?;
        self.forget_old(now);
        let all = self.logins.read()?;
        let login = all.iter().find(|it| it.0 == name);
        let (_, hash) = login.ok_or_else(|| format!("`{name}` has no login"))?;
        let secret = random().map_err(|error| format!("/dev/urandom: {error}"))?;
        let path = self.path(&secret);
        let mut options = OpenOptions::new();
        let file = options.write(true).create_new(true).mode(0o600).open(&path);
        let until = now + lasts.as_secs();
        file.and_then(|mut file| file.write_all(format!("{name} {hash} {until}\n").as_bytes()))
            .map_err(|error| Self::at(&path, &error))?;
        Ok(secret)
    }

    fn read(path: &Path) -> io::Result<Option<(String, Name, u64)>> {
        let text = match fs::read_to_string(path) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            text => text?,
        };
        let one = || {
            let mut words = text.strip_suffix('\n')?.split(' ');
            let all = (words.next()?, words.next()?, words.next()?);
            Some((all.0.to_string(), Name::read(all.1)?, all.2.parse().ok()?))
        };
        // Half of a file isn't a session.
        Ok(one())
    }

    /// Who has this secret in a cookie. Nobody when it ended, or when the login isn't the same any more.
    pub fn whose(&self, secret: &str, now: u64) -> Result<Option<String>, String> {
        let path = self.path(secret);
        let kept = Self::read(&path).map_err(|error| Self::at(&path, &error))?;
        let Some((name, hash, _)) = kept.filter(|it| now < it.2) else {
            return Ok(None);
        };
        let all = self.logins.read()?;
        let counts = all.iter().any(|it| it.0 == name && same(it.1, hash));
        Ok(counts.then_some(name))
    }

    pub fn end(&self, secret: &str) -> Result<(), String> {
        let path = self.path(secret);
        match fs::remove_file(&path) {
            Err(error) if error.kind() != ErrorKind::NotFound => Err(Self::at(&path, &error)),
            _ => Ok(()),
        }
    }

    /// Those that ended, so that they don't get more and more.
    fn forget_old(&self, now: u64) {
        for entry in fs::read_dir(&self.folder).into_iter().flatten().flatten() {
            let path = entry.path();
            // One that is written just now has no end yet, and stays.
            if let Ok(Some((_, _, until))) = Self::read(&path)
                && until <= now
            {
                let _ = fs::remove_file(&path);
            }
        }
    }
}

/// 256 random bits as text.
pub fn random() -> io::Result<String> {
    use std::io::Read;
    let mut bytes = [0; 32];
    fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(crate::state::hex(&bytes))
}
