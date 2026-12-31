//! `drip release --refresh`: re-signs the current release of each build group with the next
//! release number and a fresh date, without recompiling scripts.

use std::collections::BTreeMap;

use drip_engine::release::{File, Key, List, Name};

use crate::{About, Build, Group, History, Plan, Release, Way, alike, back, runs, version_with};

/// What `--refresh` would make.
#[derive(Clone, PartialEq, Debug)]
pub struct Refresh {
    /// The underlying release number being refreshed (sees through earlier refreshes and rollbacks).
    pub of: u64,
    /// As that of any release, and signed like it.
    pub plan: Plan,
    /// For each build group (by short name), the list whose code and `.lines` are being refreshed.
    pub sources: BTreeMap<String, List>,
}

/// Plans a refresh release for every active build group, keeping `to_app` and every field of each
/// group's current list except `number`, `made_at` and any replacement data. Never compiles scripts and never refreshes
/// a preview release.
pub fn refresh(
    builds: &[Build],
    key: &Key,
    past: &[List],
    history: &History,
    made_at: u64,
    data: &str,
    mut file: impl FnMut(Name) -> Result<Vec<u8>, String>,
) -> Result<Refresh, Vec<String>> {
    let last = history.last().ok_or_else(|| {
        vec!["Nothing was released here yet, so there is nothing to refresh".into()]
    })?;
    let newest = builds
        .iter()
        .max_by_key(|build| build.number)
        .ok_or_else(|| vec!["No app build is in use".into()])?;
    let inside = builds.iter().map(|build| &build.app.list);
    let old: Vec<&List> = inside.chain(past).collect();
    if let Some(other) = old.iter().find(|list| list.app != newest.app.list.app) {
        return Err(vec![format!(
            "{} is another app than {}",
            other.app, newest.app.list.app
        )]);
    }
    let highest = old.iter().map(|list| list.number).max().unwrap_or(0);
    let number = highest
        .checked_add(1)
        .ok_or_else(|| vec!["there is no higher number left".into()])?;

    let mut groups = Vec::new();
    let mut sources = BTreeMap::new();
    for (short_name, same) in alike(builds) {
        let has: Vec<&List> = same
            .iter()
            .map(|build| runs(build, past, history))
            .collect();
        let now = has.iter().max_by_key(|it| it.number).expect("a build");
        // Prefer the matching sent list over `build.app.list`, which lists all APK capabilities
        // rather than only what the scripts use.
        let current = past
            .iter()
            .find(|it| it.number == now.number && it.made_for == short_name)
            .unwrap_or(now);
        if current.key != *key {
            return Err(vec![
                "The first key changed since the last release\n  Fix: run `drip release` with the second key instead of `--refresh`"
                    .into(),
            ]);
        }
        let mut list = current.clone();
        list.number = number;
        list.made_at = made_at;
        if !data.is_empty() {
            list.data = data.into();
        }
        list.encode()
            .map_err(|why| vec![format!("the list of the release: {why}")])?;
        let mut modules = BTreeMap::new();
        for f in &list.files {
            modules.insert(
                f.name,
                back::whole(f, file(f.name)).map_err(|why| vec![why])?,
            );
        }
        let mut air_assets = BTreeMap::new();
        for asset in list.air_assets.values() {
            if let std::collections::btree_map::Entry::Vacant(slot) = air_assets.entry(asset.name) {
                let picture = File {
                    name: asset.name,
                    size: asset.size,
                };
                slot.insert(back::whole(&picture, file(asset.name)).map_err(|why| vec![why])?);
            }
        }
        sources.insert(short_name.clone(), current.clone());
        groups.push(Group {
            builds: same.iter().map(|build| build.number).collect(),
            short_name,
            part: None,
            way: Way::Air(
                Release {
                    list,
                    modules,
                    air_assets,
                }
                .into(),
            ),
        });
    }
    groups.sort_by(|a, b| a.builds.cmp(&b.builds));
    Ok(Refresh {
        of: history.code_of(last),
        plan: Plan {
            number,
            version: version_with(newest, history, number),
            about: About {
                data: data.into(),
                ..About::default()
            },
            groups,
            store: None,
            newer_engine: false,
            new_hosts: Default::default(),
        },
        sources,
    })
}
