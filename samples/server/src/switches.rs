//! Switches: values an app reads without a new release.
//!
//! Overrides live in one value per app under `own/switches`, through its log
//! of values. Names, types and defaults come from the signed release lists.
use drip_server_core::Builder;
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::sync::{Arc, Mutex};

use drip_server_core::{
    Action as CoreAction, Context, Core, Failed, Query, Request, Response, Trouble, View, is_app,
};

use crate::{Own, Setup, Value as Stored, Values};

mod clock;
mod data;
mod decl;
mod edit;
mod json;
#[cfg(test)]
mod tests;

pub(crate) use data::{Action, Switches, details, fits, kind, names, shown, status};
pub use decl::Declarations;
pub(crate) use edit::{Edit, declarations, edit_action};

/// The slot name of the one value of an app.
const SLOT: &str = "app";

/// What went wrong with a switch read or change, in the status the route uses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Problem {
    Missing(String),
    Refused(String),
    Stale(String),
    Unreadable(String),
}

impl Problem {
    pub(crate) fn message(&self) -> &str {
        match self {
            Self::Missing(why) | Self::Refused(why) | Self::Stale(why) | Self::Unreadable(why) => {
                why
            }
        }
    }

    pub(crate) fn status(&self) -> u16 {
        match self {
            Self::Missing(_) => 404,
            Self::Refused(_) => 422,
            Self::Stale(_) => 409,
            Self::Unreadable(_) => 503,
        }
    }
}

#[cfg(test)]
pub(crate) fn log(setup: &Setup, app: &str) -> Result<Values, String> {
    setup.own("switches")?.values(app, SLOT)
}

/// The stored overrides of one app under a part's private folder.
pub(crate) fn values(own: &Own, app: &str) -> Result<Values, String> {
    own.values(app, SLOT)
}

pub(crate) fn read(log: &Values) -> Result<(u64, Switches), Problem> {
    match log.latest() {
        Ok(None) => Ok((0, Switches::default())),
        Ok(Some(value)) => {
            let switches = Switches::decode(&value.text).map_err(|why| {
                Problem::Unreadable(format!("The switches value for this app is damaged: {why}"))
            })?;
            Ok((value.seen, switches))
        }
        Err(error) if error.kind() == io::ErrorKind::InvalidData => Err(Problem::Unreadable(
            "The switches value for this app is damaged".into(),
        )),
        Err(error) => Err(Problem::Unreadable(format!(
            "The switches can't be read: {error}"
        ))),
    }
}

/// Applies one change in memory at the revision that was seen, without writing it.
pub(crate) fn next_state(
    log: &Values,
    declarations: &Declarations,
    field: &str,
    seen: u64,
    action: &Action,
    now: u64,
) -> Result<(Switches, String), Problem> {
    if !data::name(field) {
        return Err(Problem::Refused(
            "A switch name has 1 to 64 letters, digits and `_`, and starts with a letter".into(),
        ));
    }
    let (current, mut switches) = read(log)?;
    if current != seen {
        return Err(Problem::Stale(
            "The switches have changed. Look again".into(),
        ));
    }
    switches
        .apply(declarations, field, action, now)
        .map_err(Problem::Refused)?;
    let text = switches.encode();
    if text.len() > data::LIMIT {
        return Err(Problem::Refused(
            "These switches and waiting changes would take more than 64 KiB".into(),
        ));
    }
    Ok((switches, text))
}

/// Applies one change at the revision that was seen and writes the next value.
#[allow(clippy::too_many_arguments)]
pub(crate) fn change(
    log: &Values,
    declarations: &Declarations,
    field: &str,
    seen: u64,
    action: Action,
    who: &str,
    reason: &str,
    now: u64,
) -> Result<Stored, Problem> {
    let (_, text) = next_state(log, declarations, field, seen, &action, now)?;
    match log.change(seen, who, reason, &text) {
        Ok(value) => Ok(value),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Err(Problem::Stale(
            "The switches have changed. Look again".into(),
        )),
        Err(error) if error.kind() == io::ErrorKind::InvalidInput => Err(Problem::Refused(
            "The change has a name, reason or size that can't be stored".into(),
        )),
        Err(error) => Err(Problem::Unreadable(format!(
            "The switches can't be written: {error}"
        ))),
    }
}

struct Served {
    seen: u64,
    bytes: Vec<u8>,
}

struct Part {
    own: Own,
    core: Arc<Core>,
    cache: Mutex<BTreeMap<String, Served>>,
    known: Mutex<BTreeSet<String>>,
}

impl Part {
    fn new(setup: &Setup) -> Result<Self, String> {
        Ok(Self {
            own: setup.own("switches")?,
            core: setup.core(),
            cache: Mutex::default(),
            known: Mutex::default(),
        })
    }

    fn answer(&self, request: Request, caller: Option<&Context<'_>>) -> Result<Response, Failed> {
        let path: Vec<&str> = request.path.iter().map(String::as_str).collect();
        Ok(match path.as_slice() {
            ["ext", "switches", app] => self.public_route(&request, app),
            ["ext", "switches", app, "edit"] => match request.method.as_str() {
                "GET" => edit::get(self, caller, app),
                "POST" => edit::post(self, caller, app, &request.body),
                _ => edit::method_not_allowed(),
            },
            _ => plain(404, "Not found\n"),
        })
    }

    fn log(&self, app: &str) -> Result<Values, String> {
        self.own.values(app, SLOT)
    }

    fn notify(&self, app: &str) {
        if let Err(why) = self.core.notify(app) {
            eprintln!("switches, {app}: can't tell watches about the change: {why}");
        }
    }

    fn public_route(&self, request: &Request, app: &str) -> Response {
        if request.method != "GET" {
            return plain(405, "Method not allowed\n");
        }
        match self.public_bytes(app) {
            Ok(bytes) => Response::new(200, "application/octet-stream", bytes),
            Err(404) => plain(404, "Not found\n"),
            Err(_) => plain(503, "The switches can't be read\n"),
        }
    }

    fn exists(&self, app: &str) -> Result<bool, u16> {
        if self
            .known
            .lock()
            .unwrap_or_else(|it| it.into_inner())
            .contains(app)
        {
            return Ok(true);
        }
        let reader = self
            .core
            .context("switches", &["*"], &["*"], &[CoreAction::State])
            .map_err(|_| 503u16)?;
        match reader.state(Query::App(app)) {
            Ok(View::App { .. }) => {
                self.known
                    .lock()
                    .unwrap_or_else(|it| it.into_inner())
                    .insert(app.into());
                Ok(true)
            }
            Ok(_) => Ok(true),
            Err(Trouble::Missing(_)) => Ok(false),
            Err(_) => Err(503),
        }
    }

    fn public_bytes(&self, app: &str) -> Result<Vec<u8>, u16> {
        if !is_app(app) {
            return Err(404);
        }
        if !self.exists(app)? {
            return Err(404);
        }
        let log = self.log(app).map_err(|_| 503u16)?;
        let latest = log.latest().map_err(|_| 503u16)?;
        let seen = latest.as_ref().map_or(0, |it| it.seen);
        if let Some(saved) = self
            .cache
            .lock()
            .unwrap_or_else(|it| it.into_inner())
            .get(app)
            && saved.seen == seen
        {
            return Ok(saved.bytes.clone());
        }
        let switches = match &latest {
            None => Switches::default(),
            Some(value) => Switches::decode(&value.text).map_err(|_| 503u16)?,
        };
        let bytes = switches.file();
        self.cache
            .lock()
            .unwrap_or_else(|it| it.into_inner())
            .insert(
                app.into(),
                Served {
                    seen,
                    bytes: bytes.clone(),
                },
            );
        Ok(bytes)
    }
}

fn plain(status: u16, body: &str) -> Response {
    Response::new(status, "text/plain; charset=utf-8", body)
}

/// Adds switch routes and the clock job to a server.
pub fn switches(builder: Builder, setup: &Setup) -> Result<Builder, String> {
    setup.mark("switches");
    let part = Arc::new(Part::new(setup)?);
    let route = part.clone();
    let builder = builder.route("/ext/switches", move |request, caller| {
        route.answer(request, caller)
    });
    let clock = part;
    let actor = setup.job("switches", &[CoreAction::State]);
    Ok(builder.every(setup.settings.look, actor, move |caller| {
        clock.advance_due(caller);
        Ok(())
    }))
}
