//! Keep signed updates in a folder and decide when to offer them.
//!
//! ```
//! use drip_server_core::*;
//! use std::path::Path;
//!
//! fn send(folder: &Path, first: Key, second: Vec<u8>, parts: &[(Part, Vec<u8>)],
//!         signed: &[u8]) -> Result<Vec<Event>, Trouble> {
//!     let core = Core::open(Box::new(Folder::new(folder)?))?;
//!     let app = "in.example";
//!     let caller = core.context("Ann", &["in.example"], &["*"], &[
//!         Action::Register, Action::Put, Action::Release, Action::Override,
//!         Action::Stop, Action::Events,
//!     ])?;
//!     let initial = caller.register(app, first, second)?;
//!     let start = caller.events(app, None, 20)?.next;
//!     for (part, bytes) in parts { caller.put(app, *part, bytes)?; }
//!     let ten = Rollout::decode("10").unwrap();
//!     let sent = caller.release(app, initial.seen, signed, Delivery::With(ten))?;
//!     caller.change(app, sent.seen, MAIN, Command::Stop, "check reports")?;
//!     Ok(caller.events(app, Some(&start), 20)?.items)
//! }
//! ```
//!
//! The operator keeps [Core] and lends a [Context] to each caller. Poll [Context::events]
//! with the saved position. [Builder] runs [Core::repair] for each app.
//!
//! Give the server a private folder and a token. Only the owner can list apps.
//!
//! ```
//! use drip_server_core::*;
//! use std::{path::Path, time::Duration};
//! use drip_engine::release::sha256;
//!
//! fn serve(path: &Path, token: &str) -> Result<Running, Trouble> {
//!     let core = Core::open(Box::new(Folder::new(path)?))?;
//!     let expected = sha256(token.as_bytes());
//!     let owner = Actor::new("Ann", &["*"], &["*"], &[Action::State]);
//!     let job = Actor::new("clock", &["in.example"], &["main"],
//!                          &[Action::State, Action::Advance]);
//!     Ok(Builder::new(core)
//!         .auth(move |key| Ok((sha256(key.as_bytes()) == expected).then(|| owner.clone())))
//!         .look(|_| Ok(Channels {
//!             default: MAIN.into(),
//!             allowed: vec!["beta".into()],
//!         }))
//!         .route("/ext/status", |_, _| Ok(Response::new(200, "text/plain", "up")))
//!         .every(Duration::from_secs(60), job, |caller| {
//!             let app = "in.example";
//!             if let View::Channel { seen, channel, now, .. } =
//!                 caller.state(Query::Channel(app, MAIN))?
//!                 && (channel.begin_ready(now) || channel.step_ready(now))
//!             {
//!                 caller.change(app, seen, MAIN, Command::Advance, "due")?;
//!             }
//!             Ok(())
//!         })
//!         .start("127.0.0.1:0")?)
//! }
//! # let path = std::env::temp_dir().join(format!("drip-example-{}", std::process::id()));
//! # std::fs::create_dir(&path).unwrap();
//! # use std::io::{Read, Write};
//! # let running = serve(&path, "example").unwrap();
//! # for (token, status) in [("example",200),("exampl",401),("example2",401),("examplE",401)] {
//! #     let mut stream = std::net::TcpStream::connect(running.address).unwrap();
//! #     write!(stream, "GET /v1/state HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {token}\r\n\r\n").unwrap();
//! #     let mut reply=String::new();
//! #     stream.read_to_string(&mut reply).unwrap();
//! #     assert!(reply.starts_with(&format!("HTTP/1.1 {status} ")));
//! # }
//! # running.stop();
//! # std::fs::remove_dir_all(path).unwrap();
//! ```

mod api;
mod context;
mod events;
mod hooks;
mod http;
mod json;
mod keeper;
mod look;
mod pack;
mod patches;
mod prune;
mod server;
mod state;
mod store;
#[cfg(test)]
mod tests;
mod time;
mod watch;

pub use context::{Action, Batch, Command, Context, Delivery, Item, Query, Receipt, View};
pub use drip_engine::release::{Key, Name, Rule};
pub use events::{ChangeEntry, ChangeKind, ChangesPage, Event, Kind, Page};
pub use hooks::{Actor, Failed, Request, Response};
pub use json::Json;
pub use keeper::{Part, Trouble};
pub use look::{Channels, Look};
pub use pack::{gunzip, gzip, pack};
pub use patches::Bases;
pub use prune::{Candidate, inspect};
pub use prune::{PruneDone, PruneOptions, PrunePlan};
pub use server::{Builder, Running};
pub use state::{Channel, Going, MAIN, Rollout, Shares, State, Step, Waiting, is_app};
pub use state::{hex, read_preview_ttl, shown_span, span, unhex};
pub use store::{Dated, Folder, Meta, Store, is_plain, try_out};
pub use time::Hours;

fn clock() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// Operator access to a trusted store. Give callers only a scoped context.
pub struct Core {
    keeper: keeper::Keeper,
}

impl Core {
    /// Checks exclusive creation, verifies histories and repairs files for phones.
    pub fn open(store: Box<dyn Store>) -> Result<Self, Trouble> {
        Self::open_with_clock(store, clock)
    }

    /// Opens with a supplied Unix clock for plan, release and preview times.
    pub fn open_with_clock(
        store: Box<dyn Store>,
        now: impl Fn() -> u64 + Send + Sync + 'static,
    ) -> Result<Self, Trouble> {
        try_out(&*store)?;
        let keeper = keeper::Keeper {
            store,
            now: Box::new(now),
            seen: Default::default(),
        };
        keeper.begin()?;
        Ok(Self { keeper })
    }

    /// Retries publication and ends expired previews. Run periodically even without plans.
    pub fn repair(&self, app: &str) -> Result<(), Trouble> {
        self.keeper.repair(app)
    }

    /// The current Unix time of this server's clock.
    pub fn now(&self) -> u64 {
        (self.keeper.now)()
    }

    /// Tells watching phones that something of the app changed without adding to its log
    /// or changing `seen`. Another server on the same store hears it on its next watch tick.
    pub fn notify(&self, app: &str) -> Result<(), Trouble> {
        self.keeper.notify(app)
    }

    /// Lists unreferenced modules and patches old enough to remove.
    pub fn candidates(&self, options: PruneOptions) -> Result<PrunePlan, String> {
        prune::plan(&*self.keeper.store, options, clock())
    }

    /// Scans again before removing anything. Caller-supplied paths are never used.
    pub fn prune(&self, options: PruneOptions) -> Result<PruneDone, String> {
        let plan = self.candidates(options)?;
        prune::apply(&*self.keeper.store, &plan, &clock)
    }
}
