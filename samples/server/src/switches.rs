//! Switches: values an app reads without a new release.
//!
//! Overrides live in one value per app under `own/switches`, through its log
//! of values. Names, types and defaults come from the signed release lists.
use drip_server_core::Builder;
use std::io;

use crate::{Setup, Value as Stored, Values};

mod data;
mod decl;
#[cfg(test)]
mod tests;

pub(crate) use data::{Action, Switches, kind, shown, valid_file};
pub use decl::Declarations;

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
            Self::Missing(why)
            | Self::Refused(why)
            | Self::Stale(why)
            | Self::Unreadable(why) => why,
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

pub(crate) fn log(setup: &Setup, app: &str) -> Result<Values, String> {
    setup.own("switches")?.values(app, SLOT)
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
        .apply(declarations, field, &action, now)
        .map_err(Problem::Refused)?;
    let text = switches.encode();
    if text.len() > data::LIMIT {
        return Err(Problem::Refused(
            "These switches and waiting changes would take more than 64 KiB".into(),
        ));
    }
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

/// Adds switch routes and the clock job to a server.
pub fn switches(builder: Builder, _setup: &Setup) -> Result<Builder, String> {
    Ok(builder)
}
