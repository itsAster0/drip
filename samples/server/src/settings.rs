//! Settings for the listener, storage and plan clock.

use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::curl::is_address;
use drip_server_core::{Folder, Store, is_plain, shown_span, span};
const SETTINGS: &str = "settings";
/// The file that a new server begins with. All of it is what counts without the file too.
const FIRST: &str = "\
# What this server does. A line without `#` counts, and what isn't here has the value that stands here.
# listen 127.0.0.1:8087
# store store
# bucket none
# region us-east-1
# call 20s
# calls 16
# look 60s
";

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
    /// How often it looks for steps of plans.
    pub look: Duration,
    /// Backends that hear each new event.
    pub webhooks: Vec<String>,
    /// A backend that says who a login token is, besides the server's own logins.
    pub logins_at: Option<String>,
    /// A backend that says which channels a phone may have.
    pub looks_at: Option<String>,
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
            look: Duration::from_secs(60),
            webhooks: vec![],
            logins_at: None,
            looks_at: None,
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
            count.ok_or_else(|| format!("`{name}` is a number from 1 to {most}"))
        };
        let time = |most: u64| {
            let time = span(value).filter(|it| (1..=most).contains(it));
            let time = time.map(Duration::from_secs);
            time.ok_or_else(|| {
                let most = shown_span(most);
                format!("`{name}` is a time from 1s to {most}")
            })
        };
        match name {
            "listen" => {
                let listen = value.parse();
                self.listen = listen
                    .map_err(|_| "`listen` needs an address and port such as `127.0.0.1:8087`")?;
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
            "look" => self.look = time(3600)?,
            "webhook" => self.webhooks.push(is_address("webhook", value)?),
            "logins_at" => self.logins_at = Some(is_address("logins_at", value)?),
            "looks_at" => self.looks_at = Some(is_address("looks_at", value)?),
            _ => return Err("Unknown or invalid setting".into()),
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

impl Settings {
    /// Opens the same storage for the core or for private data.
    pub fn storage(&self) -> Result<Box<dyn Store>, String> {
        match &self.bucket {
            Some(address) => Ok(Box::new(crate::bucket::Bucket::new(address, self)?)),
            None => {
                Ok(Box::new(Folder::new(&self.store).map_err(|error| {
                    format!("{}: {error}", self.store.display())
                })?))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_are_read_or_say_what_is_wrong() {
        let temp =
            std::env::temp_dir().join(format!("sample-settings-{}", crate::random().unwrap()));
        let home = temp.join("home");
        let why = Settings::read(&home).unwrap_err();
        assert!(
            why.contains("isn't the folder of a server\n  Fix: `drip-server new "),
            "{why}"
        );
        crate::new(&home).unwrap();
        // The comments in the new file say what counts without it.
        let first = std::fs::read_to_string(home.join("settings")).unwrap();
        let written: String = first
            .lines()
            .skip(1)
            .map(|it| format!("{}\n", &it[2..]))
            .collect();
        let plain = format!("{:?}", Settings::read(&home).unwrap());
        std::fs::write(home.join("settings"), written).unwrap();
        assert_eq!(format!("{:?}", Settings::read(&home).unwrap()), plain);
        let doc = include_str!("../../../docs/server.md");
        for line in first.lines().skip(1) {
            let (name, value) = line[2..].split_once(' ').unwrap();
            assert!(
                doc.contains(&format!("| `{name}` | `{value}` |")),
                "docs/server.md lacks setting {line}"
            );
        }
        std::fs::write(home.join("settings"), &first).unwrap();
        let defaults = Settings::read(&home).unwrap();
        assert_eq!(defaults.listen, "127.0.0.1:8087".parse().unwrap());
        assert_eq!(defaults.store, home.join("store"));
        assert_eq!(defaults.bucket, None);
        assert_eq!(defaults.region, "us-east-1");
        assert_eq!(defaults.call, Duration::from_secs(20));
        assert_eq!(defaults.calls, 16);
        assert_eq!(defaults.look, Duration::from_secs(60));
        // Every option counts as written, and a bad one names its line.
        std::fs::write(
            home.join("settings"),
            "listen 0.0.0.0:9000\nstore data\nbucket https://b.example\nregion auto\ncall 5s\ncalls 2\nlook 10s\n",
        )
        .unwrap();
        let all = Settings::read(&home).unwrap();
        assert_eq!(all.listen, "0.0.0.0:9000".parse().unwrap());
        assert_eq!(all.store, home.join("data"));
        assert_eq!(all.bucket.as_deref(), Some("https://b.example"));
        assert_eq!(all.region, "auto");
        assert_eq!(all.call, Duration::from_secs(5));
        assert_eq!(all.calls, 2);
        assert_eq!(all.look, Duration::from_secs(10));
        for bad in [
            "listen",
            "listen 80",
            "store",
            "bucket",
            "bucket ftp://x.example",
            "region bad name",
            "call 0s",
            "call 301s",
            "calls 0",
            "calls x",
            "calls 101",
            "look 0s",
            "look 2h",
            "color red",
        ] {
            std::fs::write(home.join("settings"), format!("\n{bad}\n")).unwrap();
            let why = Settings::read(&home).unwrap_err();
            assert!(why.contains("settings:2: "), "{bad}: {why}");
        }
        let _ = std::fs::remove_dir_all(&temp);
    }
}
