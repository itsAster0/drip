//! A release server built from parts on the public interface of `drip-server-core`.
//!
//! `main.rs` lists the parts by reference. A [`Part`] is a reference to any
//! function that adds one independent feature to a [`Builder`]: [`logins`]
//! authenticates `Authorization: Bearer <name>:<secret>` and scopes rights,
//! [`previews`] serves `/ext/preview/<app>/<slug>`, [`plans`] advances due plan
//! starts and steps from a clock job, [`counts`] takes and reports counts,
//! [`stop_bad`] stops a bad release by itself, and [`switches`] serves
//! `/ext/switches/<app>` and runs switch plans. Leaving a part out of the list
//! leaves out that feature and nothing else. [`Setup`] gives a part the
//! settings, a private [`Own`] store, and clock job actors, so a new part needs
//! only the public interface described in `samples/server/README.md`.
mod bucket;
mod check;
mod counts;
mod curl;
mod dashboard;
mod logins;
mod outside;
mod outside_logins;
mod outside_looks;
mod own;
mod plans;
mod previews;
#[cfg(test)]
mod s3;
mod serve;
mod settings;
mod stop_bad;
mod switches;
#[cfg(test)]
mod tests;
mod time;
mod webhooks;

pub use counts::{Message, counts, counts_with};
pub use dashboard::dashboard;
pub use logins::{Logins, logins};
pub use outside_logins::outside_logins;
pub use outside_looks::outside_looks;
pub use own::{Own, Value, Values};
pub use plans::plans;
pub use previews::previews;
pub use serve::serve;
pub use settings::{Settings, new};
pub use stop_bad::stop_bad;
pub use switches::switches;
pub use webhooks::webhooks;

use drip_server_core::{Action, Actor, Builder, Core, Store};
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, Weak};

fn random() -> std::io::Result<String> {
    use std::io::Read;
    let mut bytes = [0; 32];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(drip_engine::release::Name(bytes).to_string())
}

/// A part is a reference to any function that adds one independent feature to a server.
pub type Part<'a> = &'a dyn Fn(Builder, &Setup) -> Result<Builder, String>;

/// The configuration and private storage shared by trusted parts.
#[derive(Clone)]
pub struct Setup {
    pub settings: Settings,
    store: Arc<dyn Store>,
    core: Arc<Core>,
    counts: Arc<Mutex<Option<Weak<counts::Counts>>>>,
    present: Arc<Mutex<BTreeSet<String>>>,
    auth: Arc<Mutex<Arc<Mutex<AuthSlots>>>>,
}

type AuthCheck = Arc<dyn Fn(&str) -> Option<Actor> + Send + Sync>;

#[derive(Default)]
struct AuthSlots {
    own: Option<AuthCheck>,
    outside: Option<AuthCheck>,
    installed: bool,
}

impl Setup {
    /// Opens the server and its private storage on the configured folder or bucket.
    pub fn new(settings: Settings) -> Result<Self, String> {
        let core = Core::open(settings.storage()?).map_err(|e| e.to_string())?;
        Self::with_core(settings, Arc::new(core))
    }

    /// Uses an already opened core, for instance one with a controlled clock.
    pub fn with_core(settings: Settings, core: Arc<Core>) -> Result<Self, String> {
        Ok(Self {
            store: settings.storage()?.into(),
            settings,
            core,
            counts: Arc::new(Mutex::new(None)),
            present: Arc::new(Mutex::new(BTreeSet::new())),
            auth: Arc::new(Mutex::new(Arc::new(Mutex::new(AuthSlots::default())))),
        })
    }

    /// Says that a part is in this server, for parts that show or use it.
    pub(crate) fn mark(&self, name: &str) {
        self.present
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(name.to_string());
    }

    /// Whether the named part was installed.
    pub(crate) fn marked(&self, name: &str) -> bool {
        self.present
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .contains(name)
    }

    /// Gives a part a private store below own/name.
    pub fn own(&self, name: &str) -> Result<Own, String> {
        Own::new(self.store.clone(), name)
    }

    pub(crate) fn core(&self) -> Arc<Core> {
        self.core.clone()
    }

    /// Gives a clock job only the listed operations across apps and channels.
    pub fn job(&self, name: &str, actions: &[Action]) -> Actor {
        Actor::new(name, &["*"], &["*"], actions)
    }

    /// Joins a server login check into the one auth hook, before the outside check.
    pub(crate) fn join_own_auth(
        &self,
        builder: Builder,
        check: impl Fn(&str) -> Option<Actor> + Send + Sync + 'static,
    ) -> Builder {
        self.join_auth(builder, true, Arc::new(check))
    }

    /// Joins the outside login check into the one auth hook, after the own check.
    pub(crate) fn join_outside_auth(
        &self,
        builder: Builder,
        check: impl Fn(&str) -> Option<Actor> + Send + Sync + 'static,
    ) -> Builder {
        self.join_auth(builder, false, Arc::new(check))
    }

    fn join_auth(&self, builder: Builder, own: bool, check: AuthCheck) -> Builder {
        let slots = self
            .auth
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        let installed = {
            let mut slots = slots.lock().unwrap_or_else(|error| error.into_inner());
            if own {
                slots.own = Some(check);
            } else {
                slots.outside = Some(check);
            }
            check_installed(&mut slots)
        };
        if installed {
            return builder;
        }
        builder.auth(move |token| {
            let (own, outside) = {
                let slots = slots.lock().unwrap_or_else(|error| error.into_inner());
                (slots.own.clone(), slots.outside.clone())
            };
            if let Some(own) = own
                && let Some(actor) = own(token)
            {
                return Ok(Some(actor));
            }
            if let Some(outside) = outside
                && let Some(actor) = outside(token)
            {
                return Ok(Some(actor));
            }
            Ok(None)
        })
    }

    /// Installs the selected parts in order.
    pub fn build(&self, parts: &[Part<'_>]) -> Result<Builder, String> {
        let fresh = Arc::new(Mutex::new(AuthSlots::default()));
        *self.auth.lock().unwrap_or_else(|error| error.into_inner()) = fresh;
        parts
            .iter()
            .try_fold(Builder::new(self.core.clone()), |builder, part| {
                part(builder, self)
            })
    }
}

fn check_installed(slots: &mut AuthSlots) -> bool {
    let already = slots.installed;
    slots.installed = true;
    already
}
