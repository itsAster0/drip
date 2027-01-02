//! Sends each new event of every app to the backends listed with `webhook`.
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use drip_engine::release::sha256;
use drip_server_core::{Action, Builder, Context, Core, Event, Json, Kind, Query, Store, View};

use crate::outside::Signer;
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

enum Failed {
    App(String),
    Address(String),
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
            event.channel.clone().map_or(Json::Null, Json::Text),
        ),
        (
            "release".into(),
            event.release.map_or(Json::Null, Json::Number),
        ),
        (
            "share".into(),
            event
                .share
                .map_or(Json::Null, |share| Json::Number(share.into())),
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
    let (status, _) = signer.post(address, &body, now, wait)?;
    if (200..300).contains(&status) {
        Ok(())
    } else {
        Err(format!("the address answered {status}"))
    }
}

fn address_key(address: &str) -> String {
    sha256(address.as_bytes()).to_string()
}

fn seen_path(address: &str) -> String {
    format!("seen/{}", address_key(address))
}

fn position_path(address: &str, app: &str) -> String {
    format!("positions/{}/{app}", address_key(address))
}

fn read_position(owner: &Own, path: &str) -> Result<Option<String>, String> {
    match owner.read(path, 512) {
        Ok(Some(bytes)) => String::from_utf8(bytes)
            .map(Some)
            .map_err(|_| "the saved position isn't text".into()),
        Ok(None) => Ok(None),
        Err(error) => Err(error.to_string()),
    }
}

fn write_position(owner: &Own, path: &str, text: &str) -> Result<(), String> {
    owner
        .replace(path, text.as_bytes())
        .map_err(|error| error.to_string())
}

fn send_app(
    caller: &Context<'_>,
    owner: &Own,
    signer: &Signer,
    address: &str,
    app: &str,
    core: &Core,
    wait: u64,
) -> Result<(), Failed> {
    let path = position_path(address, app);
    // No file means the app came after the address was first seen: begin at its start.
    let mut cursor = read_position(owner, &path).map_err(Failed::App)?.unwrap_or_default();
    loop {
        let page = caller
            .events(app, Some(&cursor), 1)
            .map_err(|why| Failed::App(why.to_string()))?;
        let Some(event) = page.items.into_iter().next() else {
            if page.next != cursor {
                write_position(owner, &path, &page.next).map_err(Failed::App)?;
            }
            return Ok(());
        };
        let now = core.now();
        send(signer, address, &event, now, wait).map_err(Failed::Address)?;
        write_position(owner, &path, &page.next).map_err(Failed::App)?;
        cursor = page.next;
    }
}

fn first_seen(
    caller: &Context<'_>,
    owner: &Own,
    address: &str,
    apps: &[String],
) -> Result<(), String> {
    for app in apps {
        match caller.events(app, None, 1) {
            Ok(page) => {
                if let Err(why) = write_position(owner, &position_path(address, app), &page.next) {
                    eprintln!("webhooks: {address}, {app}: {why}");
                }
            }
            Err(why) => eprintln!("webhooks: {address}, {app}: {why}"),
        }
    }
    write_position(owner, &seen_path(address), "1")
}

/// Sends events to every `webhook` address, each on its own clock job.
pub fn webhooks(builder: Builder, setup: &Setup) -> Result<Builder, String> {
    let mut builder = builder;
    let signer = Arc::new(Signer::new(&setup.settings.home));
    let core = setup.core();
    let wait = setup.settings.call.as_secs().clamp(1, 60);
    for address in &setup.settings.webhooks {
        let address = address.clone();
        let owner = setup.own("webhooks")?;
        let signer = signer.clone();
        let core = core.clone();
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
                if read_position(&owner, &seen_path(&address))?.is_none() {
                    return first_seen(caller, &owner, &address, &apps);
                }
                for app in apps {
                    match send_app(caller, &owner, &signer, &address, &app, &core, wait) {
                        Ok(()) => {}
                        Err(Failed::App(why)) => eprintln!("webhooks: {address}, {app}: {why}"),
                        Err(Failed::Address(why)) => return Err(why),
                    }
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
