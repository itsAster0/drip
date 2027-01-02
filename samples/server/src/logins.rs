//! Logins: who may call the server, and which app, channel and actions their login allows.
use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use drip_engine::release::{Name, is_channel, sha256};
use drip_server_core::{Action, Actor, Builder, is_app, is_plain};

use crate::{Settings, Setup};

const FILE: &str = "logins";
const ENV: &str = "DRIP_LOGINS";

const ALL: [Action; 16] = [
    Action::State,
    Action::Events,
    Action::Parts,
    Action::Put,
    Action::Register,
    Action::Release,
    Action::Override,
    Action::Create,
    Action::Give,
    Action::Share,
    Action::Defaults,
    Action::Cancel,
    Action::Stop,
    Action::Revert,
    Action::Preview,
    Action::Advance,
];

const CHANGE: [Action; 9] = [
    Action::Create,
    Action::Give,
    Action::Share,
    Action::Defaults,
    Action::Cancel,
    Action::Stop,
    Action::Revert,
    Action::Preview,
    Action::Advance,
];

const WORDS: [(Action, &str); 16] = [
    (Action::State, "state"),
    (Action::Events, "events"),
    (Action::Parts, "parts"),
    (Action::Put, "put"),
    (Action::Register, "register"),
    (Action::Release, "release"),
    (Action::Override, "override"),
    (Action::Create, "create"),
    (Action::Give, "give"),
    (Action::Share, "share"),
    (Action::Defaults, "defaults"),
    (Action::Cancel, "cancel"),
    (Action::Stop, "stop"),
    (Action::Revert, "revert"),
    (Action::Preview, "preview"),
    (Action::Advance, "advance"),
];

pub(crate) fn action_from_word(word: &str) -> Option<Vec<Action>> {
    match word {
        "all" => return Some(ALL.to_vec()),
        "change" => return Some(CHANGE.to_vec()),
        _ => {}
    }
    WORDS
        .iter()
        .find(|(_, name)| *name == word)
        .map(|(action, _)| vec![*action])
}

fn word_of(action: Action) -> &'static str {
    WORDS
        .iter()
        .find(|(it, _)| *it == action)
        .map(|(_, name)| *name)
        .expect("every action has a word")
}

#[derive(Clone, Debug)]
struct Entry {
    name: String,
    hash: Name,
    apps: Vec<String>,
    channels: Vec<String>,
    actions: Vec<Action>,
}

impl Entry {
    fn actor(&self) -> Actor {
        Actor {
            name: self.name.clone(),
            apps: self.apps.clone(),
            channels: self.channels.clone(),
            actions: self.actions.clone(),
        }
    }

    fn encode(&self) -> String {
        let mut line = format!("{} {}", self.name, self.hash);
        if !is_all(&self.apps) {
            for app in &self.apps {
                line.push_str(&format!(" app {app}"));
            }
        }
        if !is_all(&self.channels) {
            for channel in &self.channels {
                line.push_str(&format!(" channel {channel}"));
            }
        }
        if self.actions != ALL {
            let words: Vec<&str> = ALL
                .iter()
                .filter(|it| self.actions.contains(it))
                .map(|it| word_of(*it))
                .collect();
            line.push_str(&format!(" may {}", words.join(",")));
        }
        line
    }
}

fn is_all(names: &[String]) -> bool {
    names.len() == 1 && names[0] == "*"
}

fn login_name(name: &str) -> bool {
    is_plain(name) && name.len() <= 40
}

fn parse_line(line: &str) -> Result<Entry, String> {
    if line.is_empty() {
        return Err("the line is empty".into());
    }
    let words: Vec<&str> = line.split(' ').collect();
    if words.iter().any(|word| word.is_empty()) {
        return Err("there is an empty field".into());
    }
    if words.len() < 2 {
        return Err("there is no hash".into());
    }
    if !login_name(words[0]) {
        return Err("the name isn't one for a login".into());
    }
    let hash = Name::read(words[1]).ok_or("the hash isn't 64 hex digits")?;
    let mut apps: Option<Vec<String>> = None;
    let mut channels: Option<Vec<String>> = None;
    let mut actions: Option<Vec<Action>> = None;
    let mut at = 2;
    while at < words.len() {
        let key = words[at];
        let value = words
            .get(at + 1)
            .ok_or_else(|| format!("`{key}` has no value"))?;
        let items: Vec<&str> = value.split(',').collect();
        if items.iter().any(|item| item.is_empty()) {
            return Err("there is an empty field".into());
        }
        match key {
            "app" | "apps" => {
                let list = apps.get_or_insert_with(Vec::new);
                for item in items {
                    if item != "*" && !is_app(item) {
                        return Err("the app name isn't right".into());
                    }
                    list.push(item.to_string());
                }
            }
            "channel" | "channels" => {
                let list = channels.get_or_insert_with(Vec::new);
                for item in items {
                    if item != "*" && !is_channel(item) {
                        return Err("the channel name isn't right".into());
                    }
                    list.push(item.to_string());
                }
            }
            "may" => {
                let list = actions.get_or_insert_with(Vec::new);
                for item in items {
                    let some = action_from_word(item).ok_or("unknown word")?;
                    list.extend(some);
                }
            }
            _ => return Err("unknown word".into()),
        }
        at += 2;
    }
    let apps = normalize_names(apps.unwrap_or_else(|| vec!["*".into()]));
    let channels = normalize_names(channels.unwrap_or_else(|| vec!["*".into()]));
    let mut actions = actions.unwrap_or_else(|| ALL.to_vec());
    actions.sort_by_key(|it| ALL.iter().position(|all| all == it).unwrap_or(usize::MAX));
    actions.dedup();
    if actions.len() == ALL.len() {
        actions = ALL.to_vec();
    }
    Ok(Entry {
        name: words[0].into(),
        hash,
        apps,
        channels,
        actions,
    })
}

fn normalize_names(names: Vec<String>) -> Vec<String> {
    if names.iter().any(|it| it == "*") {
        return vec!["*".into()];
    }
    let mut out = vec![];
    for name in names {
        if !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

fn parse_text(text: &str) -> Result<Vec<Entry>, String> {
    let mut entries = vec![];
    for (at, line) in text.lines().enumerate() {
        entries.push(parse_line(line).map_err(|why| format!("line {}: {why}", at + 1))?);
    }
    Ok(entries)
}

/// Reads the file's text. A line that was cut off could lack its limits and so give more rights.
/// The end of the line says that it's whole.
fn parse_file(text: &str) -> Result<Vec<Entry>, String> {
    if !text.is_empty() && !text.ends_with('\n') {
        return Err("the last line has no end, so it may be cut off".into());
    }
    parse_text(text)
}

fn read_file(path: &Path) -> Result<Vec<Entry>, String> {
    match fs::read_to_string(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(vec![]),
        Err(error) => Err(format!("{}: {error}", path.display())),
        Ok(text) => parse_file(&text).map_err(|why| format!("{}: {why}", path.display())),
    }
}

fn write_file(path: &Path, entries: &[Entry]) -> Result<(), String> {
    let lines: String = entries
        .iter()
        .map(|entry| format!("{}\n", entry.encode()))
        .collect();
    let new = path.with_extension("new");
    let _ = fs::remove_file(&new);
    let empty_file = || {
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&new)
    };
    let made = empty_file().and_then(|mut file| {
        file.write_all(lines.as_bytes())?;
        file.sync_all()?;
        fs::rename(&new, path)
    });
    made.map_err(|error| format!("{}: {error}", path.display()))
}

struct Cache {
    seen: Option<String>,
    entries: Vec<Entry>,
    warning: Option<String>,
}

/// The logins of one server. The file is read again whenever it changes, and a damaged
/// change keeps the last good list and writes one warning.
#[derive(Clone)]
pub struct Logins {
    path: PathBuf,
    env: Vec<Entry>,
    cache: std::sync::Arc<Mutex<Cache>>,
}

impl Logins {
    /// Reads the file and DRIP_LOGINS strictly, so a bad line stops the start.
    pub fn open(home: &Path) -> Result<Self, String> {
        let path = home.join(FILE);
        let env = match std::env::var(ENV) {
            Ok(text) => parse_text(&text).map_err(|why| format!("{ENV}: {why}"))?,
            Err(std::env::VarError::NotPresent) => vec![],
            Err(std::env::VarError::NotUnicode(_)) => {
                return Err(format!("{ENV} isn't readable text"));
            }
        };
        let seen = match fs::read_to_string(&path) {
            Ok(text) => Some(text),
            Err(error) if error.kind() == ErrorKind::NotFound => None,
            Err(error) => return Err(format!("{}: {error}", path.display())),
        };
        let entries = match &seen {
            Some(text) => parse_file(text).map_err(|why| format!("{}: {why}", path.display()))?,
            None => vec![],
        };
        Ok(Self {
            path,
            env,
            cache: std::sync::Arc::new(Mutex::new(Cache {
                seen,
                entries,
                warning: None,
            })),
        })
    }

    /// Makes a login with every right, and gives `name:secret` once.
    pub fn add(&self, name: &str) -> Result<String, String> {
        self.add_limited(name, &[], &[], &ALL)
    }

    fn add_limited(
        &self,
        name: &str,
        apps: &[String],
        channels: &[String],
        actions: &[Action],
    ) -> Result<String, String> {
        if !login_name(name) {
            return Err(format!(
                "`{name}` can't be a name. It has up to 40 of a-z, A-Z, 0-9, `-`, `_` and `.`"
            ));
        }
        let mut all = read_file(&self.path)?;
        if all.iter().any(|it| it.name == name) {
            return Err(format!(
                "`{name}` has a login already\n  Fix: `drip-server-sample logout` takes it away first"
            ));
        }
        let secret = crate::random().map_err(|error| format!("/dev/urandom: {error}"))?;
        let mut actions = actions.to_vec();
        actions.sort_by_key(|it| ALL.iter().position(|all| all == it).unwrap_or(usize::MAX));
        actions.dedup();
        all.push(Entry {
            name: name.into(),
            hash: sha256(secret.as_bytes()),
            apps: normalize_names(if apps.is_empty() {
                vec!["*".into()]
            } else {
                apps.to_vec()
            }),
            channels: normalize_names(if channels.is_empty() {
                vec!["*".into()]
            } else {
                channels.to_vec()
            }),
            actions,
        });
        write_file(&self.path, &all)?;
        Ok(format!("{name}:{secret}"))
    }

    /// Takes a login away. It counts from the next request on.
    pub fn remove(&self, name: &str) -> Result<(), String> {
        let mut all = read_file(&self.path)?;
        let before = all.len();
        all.retain(|it| it.name != name);
        if all.len() == before {
            return Err(format!("`{name}` has no login"));
        }
        write_file(&self.path, &all)
    }

    fn reload(&self) {
        let mut cache = self.cache.lock().unwrap_or_else(|it| it.into_inner());
        let warn = |cache: &mut Cache, message: String| {
            if cache.warning.as_deref() != Some(&message) {
                eprintln!("{message}");
                cache.warning = Some(message);
            }
        };
        match fs::read_to_string(&self.path) {
            Ok(text) => {
                if cache.seen.as_deref() == Some(text.as_str()) {
                    return;
                }
                match parse_file(&text) {
                    Ok(entries) => {
                        cache.entries = entries;
                        cache.seen = Some(text);
                        cache.warning = None;
                    }
                    Err(why) => {
                        cache.seen = Some(text);
                        let had = !cache.entries.is_empty();
                        if had {
                            warn(
                                &mut cache,
                                format!(
                                    "{}: {why}; keeping the last good logins",
                                    self.path.display()
                                ),
                            );
                        } else {
                            warn(
                                &mut cache,
                                format!("{}: {why}; no login counts", self.path.display()),
                            );
                        }
                    }
                }
            }
            Err(error) if error.kind() == ErrorKind::NotFound => {
                if cache.seen.is_some() {
                    let had = !cache.entries.is_empty();
                    cache.seen = None;
                    cache.entries.clear();
                    if had {
                        warn(
                            &mut cache,
                            format!("{} is missing; no login counts", self.path.display()),
                        );
                    }
                }
            }
            Err(error) => {
                let message = format!(
                    "{}: {error}; keeping the last good logins",
                    self.path.display()
                );
                warn(&mut cache, message);
            }
        }
    }

    /// The actor of a right login, or nobody. All wrong names and secrets get the same answer.
    pub fn actor(&self, login: &str) -> Option<Actor> {
        let (name, secret) = login.split_once(':')?;
        if name.is_empty() || secret.is_empty() {
            return None;
        }
        let hash = sha256(secret.as_bytes());
        self.actor_by_hash(name, &hash)
    }

    /// The actor of a login with this name and login secret hash, or nobody.
    pub(crate) fn actor_by_hash(&self, name: &str, hash: &Name) -> Option<Actor> {
        self.reload();
        let cache = self.cache.lock().unwrap_or_else(|it| it.into_inner());
        let mut found = None;
        for entry in cache.entries.iter().chain(self.env.iter()) {
            let hash_ok = same(&entry.hash, hash);
            let name_ok = same_bytes(entry.name.as_bytes(), name.as_bytes());
            if hash_ok && name_ok {
                found = Some(entry.actor());
            }
        }
        found
    }
}

fn same(a: &Name, b: &Name) -> bool {
    a.0.iter()
        .zip(b.0.iter())
        .fold(0u8, |all, (a, b)| all | (a ^ b))
        == 0
}

fn same_bytes(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b.iter())
            .fold(0u8, |all, (a, b)| all | (a ^ b))
            == 0
}

/// Adds the login routes to a server.
pub fn logins(builder: Builder, setup: &Setup) -> Result<Builder, String> {
    let all = Logins::open(&setup.settings.home)?;
    setup.add_own_auth(move |token| all.actor(token));
    Ok(builder)
}

pub(crate) fn make_login(home: &Path, name: &str, args: &[&str]) -> Result<String, String> {
    let settings = Settings::read(home)?;
    let all = Logins::open(&settings.home)?;
    let limits = parse_options(args)?;
    if limits.apps.is_empty() && limits.channels.is_empty() && limits.actions == ALL {
        all.add(name)
    } else {
        all.add_limited(name, &limits.apps, &limits.channels, &limits.actions)
    }
}

pub(crate) fn command_login(home: &Path, name: &str, args: &[&str]) -> Result<(), String> {
    let secret = make_login(home, name, args)?;
    println!("{secret}");
    eprintln!(
        "Nobody can see it again. It belongs in `.keys/login` of each app, or in `DRIP_LOGIN`"
    );
    Ok(())
}

pub(crate) fn command_logout(home: &Path, name: &str) -> Result<(), String> {
    let settings = Settings::read(home)?;
    Logins::open(&settings.home)?.remove(name)
}

struct Limits {
    apps: Vec<String>,
    channels: Vec<String>,
    actions: Vec<Action>,
}

fn parse_options(args: &[&str]) -> Result<Limits, String> {
    let mut apps = vec![];
    let mut channels = vec![];
    let mut actions: Option<Vec<Action>> = None;
    let mut at = 0;
    while at < args.len() {
        let option = args[at];
        let value = args
            .get(at + 1)
            .copied()
            .ok_or_else(|| format!("`{option}` needs a value"))?;
        if value.is_empty() || value.starts_with("--") {
            return Err(format!("`{option}` needs a value"));
        }
        match option {
            "--app" => {
                if value != "*" && !is_app(value) {
                    return Err(format!("`{value}` isn't an app id"));
                }
                apps.push(value.to_string());
            }
            "--channel" => {
                if value != "*" && !is_channel(value) {
                    return Err(format!("`{value}` isn't a channel name"));
                }
                channels.push(value.to_string());
            }
            "--may" => {
                let list = actions.get_or_insert_with(Vec::new);
                for word in value.split(',') {
                    if word.is_empty() {
                        return Err("`--may` has an empty word".into());
                    }
                    let some = action_from_word(word)
                        .ok_or_else(|| format!("Unknown word `{word}` in `--may`"))?;
                    list.extend(some);
                }
            }
            other => return Err(format!("Unknown option `{other}`")),
        }
        at += 2;
    }
    let actions = match actions {
        Some(mut list) => {
            list.sort_by_key(|it| ALL.iter().position(|all| all == it).unwrap_or(usize::MAX));
            list.dedup();
            if list.len() == ALL.len() {
                ALL.to_vec()
            } else {
                list
            }
        }
        None => ALL.to_vec(),
    };
    Ok(Limits {
        apps: normalize_names(apps),
        channels: normalize_names(channels),
        actions,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    struct Temp(PathBuf);
    impl Temp {
        fn new(name: &str) -> Self {
            let home = std::env::temp_dir()
                .join(format!("sample-login-{name}-{}", crate::random().unwrap()));
            std::fs::create_dir(&home).unwrap();
            Self(home)
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_file_keeps_only_the_hash_and_a_login_gives_its_rights() {
        let temp = Temp::new("rights");
        crate::new(&temp.0).unwrap();
        let token = crate::logins::make_login(&temp.0, "ann", &[]).unwrap();
        let (name, secret) = token.split_once(':').unwrap();
        assert_eq!(name, "ann");
        assert_eq!(secret.len(), 64);
        let text = std::fs::read_to_string(temp.0.join("logins")).unwrap();
        assert!(text.starts_with("ann "));
        assert!(!text.contains(secret));
        assert_eq!(text.split_whitespace().count(), 2);
        let mode = {
            use std::os::unix::fs::PermissionsExt;
            std::fs::metadata(temp.0.join("logins"))
                .unwrap()
                .permissions()
                .mode()
        };
        assert_eq!(mode & 0o777, 0o600);
        let logins = Logins::open(&temp.0).unwrap();
        let actor = logins.actor(&token).unwrap();
        assert_eq!(actor.name, "ann");
        assert_eq!(actor.apps, ["*"]);
        assert_eq!(actor.channels, ["*"]);
        assert_eq!(actor.actions, ALL);
        assert!(logins.actor(&format!("nobody:{secret}")).is_none());
        assert!(logins.actor(&format!("ann:{}", "0".repeat(64))).is_none());
        assert_eq!(
            crate::logins::make_login(&temp.0, "ann", &[]).unwrap_err(),
            "`ann` has a login already\n  Fix: `drip-server-sample logout` takes it away first"
        );
    }

    #[test]
    fn a_limited_login_has_only_its_app_channel_and_actions() {
        let temp = Temp::new("limited");
        crate::new(&temp.0).unwrap();
        let limits = parse_options(&[
            "--app",
            "in.example",
            "--channel",
            "main",
            "--may",
            "state,share,stop",
        ])
        .unwrap();
        assert_eq!(limits.apps, ["in.example"]);
        assert_eq!(limits.channels, ["main"]);
        assert_eq!(limits.actions, [Action::State, Action::Share, Action::Stop]);
        let token = crate::logins::make_login(
            &temp.0,
            "ann",
            &[
                "--app",
                "in.example",
                "--channel",
                "main",
                "--may",
                "state,share,stop",
            ],
        )
        .unwrap();
        let text = std::fs::read_to_string(temp.0.join("logins")).unwrap();
        assert!(
            text.contains(" app in.example channel main may state,share,stop"),
            "{text}"
        );
        let actor = Logins::open(&temp.0).unwrap().actor(&token).unwrap();
        assert_eq!(actor.apps, ["in.example"]);
        assert_eq!(actor.channels, ["main"]);
        assert_eq!(actor.actions, [Action::State, Action::Share, Action::Stop]);
        let parsed = parse_text(&text).unwrap();
        assert_eq!(parsed[0].apps, ["in.example"]);
        assert_eq!(parsed[0].channels, ["main"]);
        assert_eq!(
            parsed[0].actions,
            [Action::State, Action::Share, Action::Stop]
        );
        assert!(parse_options(&["--may", "state,dance"]).is_err());
        assert!(parse_options(&["--may", "state,"]).is_err());
        assert!(parse_options(&["--app", "bad app"]).is_err());
        assert!(parse_options(&["--channel", "bad channel"]).is_err());
        assert!(parse_options(&["--unknown", "x"]).is_err());
        assert!(parse_options(&["--app"]).is_err());
    }

    #[test]
    fn an_unknown_word_or_empty_field_stops_the_start() {
        let temp = Temp::new("strict");
        let hash = sha256(b"secret");
        let good = format!("ann {hash}\n");
        for bad in [
            format!("ann {hash} may dance\n"),
            format!("ann {hash} sky topsecretvalue\n"),
            format!("ann  {hash}\n"),
            format!("ann {hash} app\n"),
            format!("ann {hash} app in.example extra\n"),
            format!("ann {hash} channel bad channel\n"),
            format!("ann {hash} app not-an-app\n"),
            format!("ann {hash} may state,,stop\n"),
            "\n".to_string(),
            "ann\n".to_string(),
            "ann notahash\n".to_string(),
        ] {
            std::fs::write(temp.0.join("logins"), &bad).unwrap();
            let why = Logins::open(&temp.0).err().unwrap();
            assert!(!why.contains(&hash.to_string()), "{why}");
            assert!(!why.contains("topsecretvalue"), "{why}");
            assert!(!why.contains("secret"), "{why}");
        }
        std::fs::write(temp.0.join("logins"), &good).unwrap();
        let logins = Logins::open(&temp.0).unwrap();
        let secret = "secret";
        assert!(logins.actor(&format!("ann:{secret}")).is_some());
        for wrong in [
            format!("nobody:{secret}"),
            format!("ann:{}", "0".repeat(64)),
            format!(":{secret}"),
            "ann:".to_string(),
            "ann".to_string(),
            String::new(),
        ] {
            assert!(logins.actor(&wrong).is_none(), "{wrong}");
        }
    }

    #[test]
    fn a_half_written_file_keeps_the_last_good_login_and_removal_counts_at_once() {
        let temp = Temp::new("reload");
        let hash = sha256(b"right");
        let secret = "right";
        let good = format!("ann {hash}\n");
        std::fs::write(temp.0.join("logins"), &good).unwrap();
        let logins = Logins::open(&temp.0).unwrap();
        let token = format!("ann:{secret}");
        assert!(logins.actor(&token).is_some());
        // Half a file keeps the last good list.
        std::fs::write(
            temp.0.join("logins"),
            format!("ann {}", &hash.to_string()[..10]),
        )
        .unwrap();
        assert!(logins.actor(&token).is_some());
        // A limited line that lost its end would be a whole line with every right.
        let limited = format!("bo {hash} app in.example may state\n");
        std::fs::write(temp.0.join("logins"), &limited).unwrap();
        let bo = format!("bo:{secret}");
        assert_eq!(logins.actor(&bo).unwrap().actions, [Action::State]);
        for end in 1..limited.len() {
            std::fs::write(temp.0.join("logins"), &limited[..end]).unwrap();
            assert_eq!(logins.actor(&bo).unwrap().actions, [Action::State]);
            assert!(Logins::open(&temp.0).is_err());
        }
        // Missing file grants nobody, even after it held a login.
        std::fs::remove_file(temp.0.join("logins")).unwrap();
        assert!(logins.actor(&token).is_none());
        // A complete new file counts at once, and a removed login stops at once.
        std::fs::write(temp.0.join("logins"), &good).unwrap();
        assert!(logins.actor(&token).is_some());
        logins.remove("ann").unwrap();
        assert!(logins.actor(&token).is_none());
        // The empty file left after the last logout is a valid list with nobody.
        assert!(Logins::open(&temp.0).is_ok());
    }
}
