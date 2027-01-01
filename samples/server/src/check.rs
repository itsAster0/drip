//! Reads a store without changing it and says what is damaged.
use std::collections::BTreeSet;
use std::path::Path;

use drip_engine::release::{List, MAX_FILE, Name, sha256};
use drip_server_core::{Store, gunzip, inspect, is_app};

use crate::Settings;

const OPEN: &str = "Warning: everybody can read `apps/` in the bucket, with the history of each app\n  Fix: only `files/` and the folder of each app are for everybody";

pub(crate) fn check(home: &Path) -> Result<(), String> {
    let settings = Settings::read(home)?;
    let store = settings.storage()?;
    let bad = check_store(&*store)?;
    if bad.is_empty() {
        println!("Nothing is damaged");
        return Ok(());
    }
    Err(bad.join("\n"))
}

fn check_store(store: &dyn Store) -> Result<Vec<String>, String> {
    let mut bad = vec![];
    for app in store
        .list("apps")
        .map_err(|error| at("apps", error))?
        .into_iter()
        .filter(|name| is_app(name))
    {
        let state = match inspect(store, &app) {
            Ok(state) => state,
            Err(why) => {
                bad.push(why);
                continue;
            }
        };
        println!(
            "{app}: {} releases, {} bytes of modules",
            state.slips.len(),
            state.room
        );
        check_names(store, &format!("apps/{app}/papers"), &mut bad)?;
        check_live_files(store, &app, &state, &mut bad)?;
        let path = format!("apps/{app}/state");
        if store.is_public(&path).map_err(|error| at(&path, error))? {
            bad.push(OPEN.into());
        }
    }
    check_files(store, &mut bad)?;
    Ok(bad)
}

fn check_names(store: &dyn Store, folder: &str, bad: &mut Vec<String>) -> Result<(), String> {
    let names = store.list(folder).map_err(|error| at(folder, error))?;
    for some in names.chunks(64) {
        let paths: Vec<String> = some.iter().map(|name| format!("{folder}/{name}")).collect();
        let all = store
            .read_all(&paths, MAX_FILE as usize)
            .map_err(|error| at(folder, error))?;
        for (name, bytes) in some.iter().zip(all) {
            let right = bytes.map(|bytes| sha256(&bytes).to_string());
            if right.as_ref() != Some(name) {
                bad.push(format!(
                    "{name} is damaged. Whoever has the release sends it again with `drip sync`"
                ));
            }
        }
    }
    Ok(())
}

fn check_live_files(
    store: &dyn Store,
    app: &str,
    state: &drip_server_core::State,
    bad: &mut Vec<String>,
) -> Result<(), String> {
    let mut modules = BTreeSet::new();
    let mut pictures = BTreeSet::new();
    let mut inspect_list = |paper: Name, bytes: &[u8], signed: bool, bad: &mut Vec<String>| {
        let unsigned = if signed {
            let Some((len, rest)) = bytes.split_first_chunk::<4>() else {
                bad.push(format!("apps/{app}/papers/{paper} is damaged"));
                return;
            };
            let len = u32::from_le_bytes(*len) as usize;
            let Some(body) = rest.get(len..) else {
                bad.push(format!("apps/{app}/papers/{paper} is damaged"));
                return;
            };
            body
        } else {
            bytes
        };
        match List::decode(unsigned) {
            Ok(list) => {
                modules.extend(list.files.iter().map(|it| it.name));
                pictures.extend(list.air_assets.values().map(|it| it.name));
            }
            Err(why) => bad.push(format!("apps/{app}/papers/{paper}: {why}")),
        }
    };
    for signed in state.live_papers() {
        let path = format!("apps/{app}/papers/{signed}");
        match store
            .read(&path, MAX_FILE as usize)
            .map_err(|error| at(&path, error))?
        {
            Some(bytes) if sha256(&bytes) == signed => inspect_list(signed, &bytes, true, bad),
            Some(_) => {}
            None => bad.push(format!("{path} is missing")),
        }
    }
    for (_, slip) in state.slips.values() {
        if let Some((_, build_list, _)) = slip.build {
            let path = format!("apps/{app}/papers/{build_list}");
            match store
                .read(&path, MAX_FILE as usize)
                .map_err(|error| at(&path, error))?
            {
                Some(bytes) if sha256(&bytes) == build_list => {
                    inspect_list(build_list, &bytes, false, bad)
                }
                Some(_) => {}
                None => bad.push(format!("{path} is missing")),
            }
        }
    }
    let existing: BTreeSet<String> = store
        .list("files")
        .map_err(|error| at("files", error))?
        .into_iter()
        .collect();
    for name in modules {
        let plain = name.to_string();
        let packed = format!("{plain}.gz");
        if !existing.contains(&plain) && !existing.contains(&packed) {
            bad.push(format!(
                "files/{plain} is missing for {app}. Whoever has the release sends it again with `drip sync`"
            ));
        }
    }
    for name in pictures {
        let plain = name.to_string();
        if !existing.contains(&plain) {
            bad.push(format!(
                "files/{plain} is missing for {app}. Whoever has the release sends it again with `drip sync`"
            ));
        }
    }
    Ok(())
}

fn check_files(store: &dyn Store, bad: &mut Vec<String>) -> Result<(), String> {
    let names = store.list("files").map_err(|error| at("files", error))?;
    for some in names.chunks(64) {
        let paths: Vec<String> = some.iter().map(|name| format!("files/{name}")).collect();
        let all = store
            .read_all(&paths, MAX_FILE as usize)
            .map_err(|error| at("files", error))?;
        for (name, bytes) in some.iter().zip(all) {
            let good = match (name.strip_suffix(".gz"), bytes) {
                (Some(stem), Some(packed)) => Name::read(stem).is_some_and(|hash| {
                    gunzip(&packed, MAX_FILE as usize)
                        .ok()
                        .is_some_and(|plain| sha256(&plain) == hash)
                }),
                (None, Some(plain)) => Name::read(name).is_some_and(|hash| sha256(&plain) == hash),
                (_, None) => false,
            };
            if !good {
                bad.push(format!(
                    "{name} is damaged. Whoever has the release sends it again with `drip sync`"
                ));
            }
        }
    }
    Ok(())
}

fn at(path: &str, error: std::io::Error) -> String {
    format!("{path}: {error}")
}
