//! Grants are checked at the same boundary for local and remote callers.
use crate::{
    Channel, Core, Part, Rollout, State, Trouble, is_app,
    keeper::{Done, Keeper},
    state::{Book, Change},
};
use drip_engine::release::{Key, MAX_FILE, is_channel};
use drip_release::MAX_SLIP;

/// Permission for one operation or one kind of channel change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    State,
    Events,
    Parts,
    Put,
    Register,
    Release,
    Override,
    Create,
    Give,
    Share,
    Defaults,
    Cancel,
    Stop,
    Revert,
    Preview,
    Advance,
}

/// An admitted caller. Only the owner of a [Core] can grant rights.
pub struct Context<'a> {
    pub(crate) stopped: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    pub(crate) deadline: Option<std::time::Instant>,
    pub(crate) keeper: &'a Keeper,
    actor: &'a str,
    apps: &'a [&'a str],
    channels: &'a [&'a str],
    actions: &'a [Action],
}

/// Select all visible app names, a whole app or a single channel.
pub enum Query<'a> {
    Apps,
    App(&'a str),
    Channel(&'a str, &'a str),
}

/// A detached answer. Use `seen` when acting on it. Times are Unix seconds.
#[derive(Debug)]
pub enum View {
    Apps(Vec<String>),
    App {
        seen: u64,
        now: u64,
        published: Option<u64>,
        state: Box<State>,
    },
    Channel {
        seen: u64,
        now: u64,
        published: Option<u64>,
        channel: Box<Channel>,
        back: Option<u64>,
    },
}

/// How a signed slip enters its channels. Preview lifetime is in seconds.
#[derive(Debug)]
pub enum Delivery {
    Default,
    With(Rollout),
    Preview(u64),
}

/// A checked request on one channel. Only Advance may run a due start or step.
#[derive(Debug)]
pub enum Command {
    Create,
    Give { release: u64, rollout: Rollout },
    Share(Rollout),
    Defaults(Rollout),
    Stop,
    Revert(u64),
    Cancel,
    Preview(u64),
    Expire,
    Advance,
}

/// Read the bytes, or only check what still needs uploading.
pub enum Batch {
    Read,
    Missing,
}

/// One answer per part in the order requested.
#[derive(Debug, PartialEq, Eq)]
pub enum Item {
    Bytes(Vec<u8>),
    Present,
    Missing,
}

/// The committed revision. If `late`, repair still has work to do.
#[derive(Debug, PartialEq, Eq)]
pub struct Receipt {
    pub seen: u64,
    pub late: bool,
}

impl From<Done> for Receipt {
    fn from(done: Done) -> Self {
        Self {
            seen: done.book.count(),
            late: done.late.is_some(),
        }
    }
}

pub(crate) fn line(text: &str, limit: usize) -> bool {
    text.len() <= limit && text.trim() == text && !text.contains(char::is_control)
}
fn invalid() -> Trouble {
    Trouble::Refused("Invalid name, size or value".into())
}

impl Core {
    /// Grants the listed rights. Use `"*"` for every app or every channel. An empty list grants nothing.
    pub fn context<'a>(
        &'a self,
        actor: &'a str,
        apps: &'a [&'a str],
        channels: &'a [&'a str],
        actions: &'a [Action],
    ) -> Result<Context<'a>, Trouble> {
        if actor.is_empty()
            || !line(actor, 120)
            || apps.len() > 1024
            || channels.len() > 1024
            || actions.len() > 64
            || !apps.iter().all(|&name| name == "*" || is_app(name))
            || !channels.iter().all(|&name| name == "*" || is_channel(name))
        {
            return Err(invalid());
        }
        Ok(Context {
            stopped: None,
            deadline: None,
            keeper: &self.keeper,
            actor,
            apps,
            channels,
            actions,
        })
    }
}

fn includes(names: &[&str], name: &str) -> bool {
    names.contains(&"*") || names.contains(&name)
}

impl Context<'_> {
    /// The name of whoever is acting.
    pub fn actor(&self) -> &str {
        self.actor
    }

    /// Whether the caller may do the action on the app for `channel`. A channel of `"*"`
    /// asks for every channel.
    pub fn may(&self, app: &str, channel: &str, action: Action) -> bool {
        if self.check(app, action).is_err() {
            return false;
        }
        if channel == "*" {
            self.sees(None)
        } else {
            is_channel(channel) && self.sees(Some(channel))
        }
    }

    /// Whether the caller may do the action on any channel of the app.
    pub fn may_app(&self, app: &str, action: Action) -> bool {
        self.check(app, action).is_ok()
    }

    fn live(&self) -> Result<(), Trouble> {
        if self
            .stopped
            .as_ref()
            .is_some_and(|flag| flag.load(std::sync::atomic::Ordering::Acquire))
            || self
                .deadline
                .is_some_and(|end| std::time::Instant::now() >= end)
        {
            return Err(Trouble::Denied);
        }
        Ok(())
    }
    pub(crate) fn check(&self, app: &str, action: Action) -> Result<(), Trouble> {
        self.live()?;
        if !is_app(app) {
            return Err(invalid());
        }
        if !self.actions.contains(&action) || !includes(self.apps, app) || self.channels.is_empty()
        {
            return Err(Trouble::Denied);
        }
        Ok(())
    }

    pub(crate) fn sees(&self, channel: Option<&str>) -> bool {
        includes(self.channels, channel.unwrap_or("*"))
    }

    fn whole(&self, app: &str, action: Action) -> Result<(), Trouble> {
        self.check(app, action)?;
        self.sees(None).then_some(()).ok_or(Trouble::Denied)
    }

    fn observed(&self, app: &str, seen: u64) -> Result<Book, Trouble> {
        let book = self.keeper.book(app)?;
        if book.count() != seen {
            return Err(Trouble::Changed("The app has changed. Look again".into()));
        }
        Ok(book)
    }

    /// Reads the latest committed state within the grant.
    pub fn state(&self, query: Query<'_>) -> Result<View, Trouble> {
        let app = match query {
            Query::Apps => {
                self.live()?;
                if !self.actions.contains(&Action::State)
                    || self.channels.is_empty()
                    || self.apps.is_empty()
                {
                    return Err(Trouble::Denied);
                }
                let mut apps = self.keeper.apps()?;
                apps.retain(|name| includes(self.apps, name));
                return Ok(View::Apps(apps));
            }
            Query::App(app) => {
                self.whole(app, Action::State)?;
                app
            }
            Query::Channel(app, name) => {
                self.check(app, Action::State)?;
                if !is_channel(name) {
                    return Err(invalid());
                }
                if !self.sees(Some(name)) {
                    return Err(Trouble::Denied);
                }
                app
            }
        };
        let book = self.keeper.book(app)?;
        let seen = book.count();
        let published = self.keeper.published(app);
        let now = (self.keeper.now)();
        if let Query::Channel(_, name) = query {
            let channel = book
                .state
                .channels
                .get(name)
                .ok_or_else(|| Trouble::Missing("No such channel".into()))?;
            let back = book.state.can_take_back(name).ok();
            Ok(View::Channel {
                seen,
                now,
                published,
                channel: Box::new(channel.clone()),
                back,
            })
        } else {
            Ok(View::App {
                seen,
                now,
                published,
                state: Box::new(book.state),
            })
        }
    }

    /// Checks up to 64 parts. Reads return at most 16 MiB together. Missing probes refresh stale modules.
    pub fn parts(&self, app: &str, mode: Batch, parts: &[Part]) -> Result<Vec<Item>, Trouble> {
        self.whole(app, Action::Parts)?;
        if parts.len() > 64 {
            return Err(invalid());
        }
        self.keeper.book(app)?;
        match mode {
            Batch::Missing => {
                let missing = self.keeper.lacks(app, &parts.iter().copied().collect())?;
                Ok(parts
                    .iter()
                    .map(|it| {
                        if missing.contains(it) {
                            Item::Missing
                        } else {
                            Item::Present
                        }
                    })
                    .collect())
            }
            Batch::Read => {
                let mut total = 0;
                let mut items = Vec::new();
                for some in parts.chunks(4) {
                    for got in self.keeper.parts(app, some)? {
                        items.push(match got {
                            Ok(bytes) => {
                                total += bytes.len();
                                if total > 16 << 20 {
                                    return Err(invalid());
                                }
                                Item::Bytes(bytes)
                            }
                            Err(Trouble::Missing(_)) => Item::Missing,
                            Err(other) => return Err(other),
                        });
                    }
                }
                Ok(items)
            }
        }
    }

    /// Stores one module or paper under its digest, repairing a damaged copy.
    pub fn put(&self, app: &str, part: Part, bytes: &[u8]) -> Result<(), Trouble> {
        self.whole(app, Action::Put)?;
        if bytes.len() > MAX_FILE as usize {
            return Err(invalid());
        }
        self.keeper.book(app)?;
        self.keeper.put(app, part, bytes)
    }

    /// Binds a new app to its two distinct P-256 public keys.
    pub fn register(&self, app: &str, first: Key, second: Vec<u8>) -> Result<Receipt, Trouble> {
        self.whole(app, Action::Register)?;
        if first.turn > crate::keeper::MAX_TURN
            || first.public.len() != 91
            || second.len() != 91
            || second == first.public
            || !public_key(&first.public)?
            || !public_key(&second)?
        {
            return Err(invalid());
        }
        self.keeper
            .add_app(app, first, second, self.actor)
            .map(Into::into)
    }

    /// Verifies a signed slip and its parts against the observed app, then commits the release and its first share together.
    pub fn release(
        &self,
        app: &str,
        seen: u64,
        signed: &[u8],
        delivery: Delivery,
    ) -> Result<Receipt, Trouble> {
        self.whole(app, Action::Release)?;
        if signed.len() > MAX_SLIP {
            return Err(invalid());
        }
        let (rollout, preview) = match delivery {
            Delivery::Default => (None, None),
            Delivery::With(it) => {
                self.check(app, Action::Override)?;
                validate(&it)?;
                (Some(it), None)
            }
            Delivery::Preview(seconds) => {
                self.check(app, Action::Preview)?;
                lifetime(seconds)?;
                (None, Some(seconds))
            }
        };
        let book = self.keeper.book(app)?;
        if book.count() != seen {
            // A reply can be lost after commit, even across a key change. Only
            // the exact signed bytes establish that this upload already landed.
            let digest = drip_engine::release::sha256(signed);
            if let Some((number, _)) = book
                .state
                .slips
                .iter()
                .find(|(_, (name, _))| *name == digest)
            {
                return Err(Trouble::Changed(format!(
                    "Release {number} is already here"
                )));
            }
            return Err(Trouble::Changed("The app has changed. Look again".into()));
        }
        self.keeper
            .take_release(book, signed, rollout, preview, self.actor)
            .map(Into::into)
    }

    /// Builds the change one command makes at the observed revision, without writing it.
    fn prepare(
        &self,
        app: &str,
        seen: u64,
        channel: &str,
        command: Command,
    ) -> Result<(Book, Change, u64), Trouble> {
        if !is_channel(channel) {
            return Err(invalid());
        }
        let action = match &command {
            Command::Create => Action::Create,
            Command::Give { .. } => Action::Give,
            Command::Share(_) => Action::Share,
            Command::Defaults(_) => Action::Defaults,
            Command::Cancel => Action::Cancel,
            Command::Stop => Action::Stop,
            Command::Revert(_) => Action::Revert,
            Command::Preview(_) | Command::Expire => Action::Preview,
            Command::Advance => Action::Advance,
        };
        self.check(app, action)?;
        if !self.sees(Some(channel))
            || (matches!(action, Action::Defaults | Action::Revert) && !self.sees(None))
        {
            return Err(Trouble::Denied);
        }
        let book = self.observed(app, seen)?;
        let at = (self.keeper.now)();
        let channel = channel.to_owned();
        let change = match command {
            Command::Create => Change::Channel(channel),
            Command::Give { release, rollout } => {
                validate(&rollout)?;
                let Rollout {
                    shares,
                    rule,
                    hours,
                    at,
                } = rollout;
                Change::Give {
                    channel,
                    release,
                    shares,
                    rule,
                    hours,
                    at,
                }
            }
            Command::Share(it) => {
                validate(&it)?;
                let Rollout {
                    shares,
                    rule,
                    hours,
                    at,
                } = it;
                Change::Share {
                    channel,
                    shares,
                    rule,
                    hours,
                    at,
                }
            }
            Command::Defaults(it) => {
                validate(&it)?;
                if it.at.is_some() {
                    return Err(invalid());
                }
                Change::New {
                    channel,
                    shares: it.shares,
                    rule: it.rule,
                    hours: it.hours,
                }
            }
            Command::Stop => Change::Stop(channel),
            Command::Revert(release) => {
                if book
                    .state
                    .can_take_back(&channel)
                    .map_err(Trouble::Refused)?
                    != release
                {
                    return Err(invalid());
                }
                for list in book.state.ways_back_from(release) {
                    self.keeper.part(app, Part::Paper(list.signed))?;
                }
                Change::Revert { channel, release }
            }
            Command::Cancel => Change::Cancel(channel),
            Command::Preview(ttl) => {
                lifetime(ttl)?;
                Change::Preview { channel, ttl }
            }
            Command::Expire => Change::Expire(channel),
            Command::Advance => book
                .state
                .channels
                .get(&channel)
                .and_then(|it| it.advance(&channel, at))
                .ok_or_else(|| Trouble::Refused("No step is due".into()))?,
        };
        self.live()?;
        Ok((book, change, at))
    }

    /// The state a command would leave, with the same checks and revision as [`Context::change`], writing nothing.
    pub fn after(
        &self,
        app: &str,
        seen: u64,
        channel: &str,
        command: Command,
    ) -> Result<State, Trouble> {
        let (book, change, at) = self.prepare(app, seen, channel, command)?;
        let mut state = book.state;
        state.apply(&change, at).map_err(Trouble::Refused)?;
        Ok(state)
    }

    /// Changes one channel at the observed revision, recording a short reason with the caller.
    pub fn change(
        &self,
        app: &str,
        seen: u64,
        channel: &str,
        command: Command,
        reason: &str,
    ) -> Result<Receipt, Trouble> {
        if !line(reason, 240) {
            return Err(invalid());
        }
        let (book, change, at) = self.prepare(app, seen, channel, command)?;
        let book = self.keeper.commit(book, change, self.actor, reason, at)?;
        Ok(self.keeper.done(book).into())
    }
}

fn validate(rollout: &Rollout) -> Result<(), Trouble> {
    if rollout.shares.then.len() > 10
        || Rollout::decode(&rollout.encode()).as_ref() != Some(rollout)
    {
        return Err(invalid());
    }
    Ok(())
}
fn lifetime(seconds: u64) -> Result<(), Trouble> {
    if !(crate::state::MIN_PREVIEW_TTL..=crate::state::MAX_PREVIEW_TTL).contains(&seconds) {
        return Err(invalid());
    }
    Ok(())
}

/// Check the same X.509 P-256 form as drip-release, including the public point.
pub(crate) fn public_key(bytes: &[u8]) -> Result<bool, Trouble> {
    use std::{
        io::Write,
        process::{Command, Stdio},
    };
    const PREFIX: [u8; 27] = [
        0x30, 0x59, 0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06, 0x08,
        0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07, 0x03, 0x42, 0x00, 0x04,
    ];
    if bytes.len() != 91 || !bytes.starts_with(&PREFIX) {
        return Ok(false);
    }
    let mut child = Command::new("openssl")
        .args(["pkey", "-pubin", "-inform", "DER", "-pubcheck", "-noout"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let wrote = child.stdin.take().expect("piped input").write_all(bytes);
    let status = child.wait()?;
    wrote?;
    Ok(status.success())
}
