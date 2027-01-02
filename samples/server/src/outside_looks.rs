//! Asks a backend beside the server which channels a phone may have.
use std::collections::BTreeMap;
use std::sync::Arc;

use drip_server_core::{Builder, Channels, Failed, Json};

use crate::Setup;
use crate::outside::{self, Signer};

fn channels_from(answer: &[u8]) -> Result<Channels, String> {
    let map = outside::fields(answer, &["channel", "channels"])
        .ok_or_else(|| "the answer isn't right".to_string())?;
    let default =
        outside::text(&map, "channel").ok_or_else(|| "the answer isn't right".to_string())?;
    let allowed =
        outside::texts(&map, "channels").ok_or_else(|| "the answer isn't right".to_string())?;
    Ok(Channels { default, allowed })
}

/// Adds the outside look hook when `looks_at` is set.
pub fn outside_looks(builder: Builder, setup: &Setup) -> Result<Builder, String> {
    let Some(address) = setup.settings.looks_at.clone() else {
        return Ok(builder);
    };
    let signer = Arc::new(Signer::new(&setup.settings.home));
    let core = setup.core();
    Ok(builder.look(move |look| {
        let body = BTreeMap::from([
            ("app".to_string(), Json::Text(look.app.to_string())),
            ("data".to_string(), Json::Text(look.data.to_string())),
            (
                "picked".to_string(),
                look.picked
                    .map_or(Json::Null, |it| Json::Text(it.to_string())),
            ),
            ("own".to_string(), Json::Text(look.own.to_string())),
            ("runs".to_string(), Json::Number(look.runs)),
            ("ready".to_string(), Json::Number(look.ready)),
        ]);
        let body = outside::json(body).map_err(|why| {
            eprintln!("outside_looks: {why}");
            Failed
        })?;
        let now = core.now();
        let (status, answer) = signer.post_for(&address, &body, now, 1.6).map_err(|why| {
            eprintln!("outside_looks: {why}");
            Failed
        })?;
        if !(200..300).contains(&status) {
            eprintln!("outside_looks: the address answered {status}");
            return Err(Failed);
        }
        channels_from(&answer).map_err(|why| {
            eprintln!("outside_looks: {why}");
            Failed
        })
    }))
}
