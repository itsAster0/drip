//! Sends each new event of every app to the backends listed with `webhook`.
use std::collections::BTreeMap;
use std::io;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use drip_engine::release::sha256;
use drip_server_core::{Action, Builder, Context, Event, Json, Kind, Query, View};

use crate::outside::{self, Signer};
use crate::{Own, Setup};

/// The longest wait after a failure.
const MOST: Duration = Duration::from_secs(600);

#[derive(Default)]
struct Backoff {
    failures: u32,
    until: Option<Instant>,
}

fn wait_for(failures: u32) -> Duration {
    let seconds = 1u64 << failures.saturating_sub(1).min(11);
    Duration::from_secs(seconds).min(MOST)
}

fn event_json(event: &Event) -> BTreeMap<String, Json> {
    let kind = match event.kind {
        Kind::Released => "released",
        Kind::Created => "created",
        Kind::Moved => "moved",
        Kind::Increased => "increased",
        Kind::Stopped => "stopped",
        Kind::Reverted => "reverted",
    };
    BTreeMap::from([
        ("id".into(), Json::Text(event.id.clone())),
        ("app".into(), Json::Text(event.app.clone())),
        ("seen".into(), Json::Number(event.seen)),
        ("at".into(), Json::Number(event.at)),
        ("kind".into(), Json::Text(kind.into())),
        (
            "channel".into(),
            event
                .channel
                .clone()
                .map_or(Json::Null, Json::Text),
        ),
        (
            "release".into(),
            event.release.map_or(Json::Null, Json::Number),
        ),
        (
            "share".into(),
            event.share.map_or(Json::Null, |share| Json::Number(share.into())),
        ),
        ("filtered".into(), Json::Bool(event.filtered)),
        ("by".into(), Json::Text(event.by.clone())),
        ("reason".into(), Json::Text(event.reason.clone())),
    ])
}

fn send(
    signer: &Signer,
    address: &str,
    event: &Event,
    now: u64,
    wait: u64,
) -> Result<(), String> {
    let body = Json::Object(event_json(event))
        .encode()
        .ok_or_else(|| "the event is too large".to_string())?;
    let (status, answer) = signer.post(address, &body, now, wait)?;
    if !(200..300).contains(&status) {
        return Err(format!("the address answered {status}"));
    }
    if outside::fields(&answer, &[]).is_none() {
        return Err("the answer isn't an empty JSON object".into());
    }
    Ok(())
}

fn send_app(
    caller: &Context<'_>,
    owner: &Own,
    signer: &Signer,
    address: &str,
    app: &str,
    now: u64,
    wait: u64,
) -> Result<(), String> {
    let key = format!("outside-{}", sha256(address.as_bytes()));
    let log = owner.values(app, &key)?;
    let latest = log.latest().map_err(|error| error.to_string())?;
    let (mut seen, mut cursor) = match latest {
        Some(value) => (value.seen, value.text),
        None => {
            let page = caller.events(app, None, 1).map_err(|why| why.to_string())?;
            match log.change(0, "webhooks", "first seen", &page.next) {
                Ok(_) => return Ok(()),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => return Ok(()),
                Err(error) => return Err(error.to_string()),
            }
        }
    };
    loop {
        let page = caller
            .events(app, Some(&cursor), 256)
            .map_err(|why| why.to_string())?;
        if page.items.is_empty() {
            return Ok(());
        }
        for event in page.items {
            send(signer, address, &event, now, wait)?;
            match log.change(seen, "webhooks", "sent", &event.id) {
                Ok(value) => {
                    seen = value.seen;
                    cursor = value.text;
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                    let latest = log
                        .latest()
                        .map_err(|error| error.to_string())?
                        .ok_or_else(|| "the position went away".to_string())?;
                    seen = latest.seen;
                    cursor = latest.text;
                    break;
                }
                Err(error) => return Err(error.to_string()),
            }
        }
    }
}

fn caller_now(caller: &Context<'_>) -> u64 {
    if let Ok(View::Apps(apps)) = caller.state(Query::Apps)
        && let Some(app) = apps.first()
        && let Ok(View::App { now, .. }) = caller.state(Query::App(app))
    {
        return now;
    }
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// Sends events to every `webhook` address, each on its own clock job.
pub fn webhooks(builder: Builder, setup: &Setup) -> Result<Builder, String> {
    let mut builder = builder;
    let signer = Arc::new(Signer::new(&setup.settings.home));
    let wait = setup.settings.call.as_secs().clamp(1, 60);
    for address in &setup.settings.webhooks {
        let address = address.clone();
        let owner = setup.own("webhooks")?;
        let signer = signer.clone();
        let actor = setup.job("webhooks", &[Action::State, Action::Events]);
        let backoff = Arc::new(Mutex::new(Backoff::default()));
        builder = builder.every(setup.settings.look, actor, move |caller| {
            {
                let backoff = backoff.lock().unwrap_or_else(|it| it.into_inner());
                if backoff.until.is_some_and(|until| Instant::now() < until) {
                    return Ok(());
                }
            }
            let result = (|| -> Result<(), String> {
                let apps = match caller.state(Query::Apps) {
                    Ok(View::Apps(apps)) => apps,
                    Ok(_) => return Err("the apps can't be read".into()),
                    Err(why) => return Err(why.to_string()),
                };
                let now = caller_now(caller);
                for app in apps {
                    send_app(caller, &owner, &signer, &address, &app, now, wait)?;
                }
                Ok(())
            })();
            let mut backoff = backoff.lock().unwrap_or_else(|it| it.into_inner());
            match result {
                Ok(()) => {
                    backoff.failures = 0;
                    backoff.until = None;
                }
                Err(why) => {
                    backoff.failures = backoff.failures.saturating_add(1);
                    backoff.until = Some(Instant::now() + wait_for(backoff.failures));
                    eprintln!("webhooks: {address}: {why}");
                }
            }
            Ok(())
        });
    }
    Ok(builder)
}
