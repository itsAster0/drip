//! Makes releases on the developer's computer: which app build gets what, whether the store is needed and why, and the
//! signature. `docs/release.md` has the rules. The compiler and the command `drip release` come on top of this.
//!
//! [`plan`] decides, and its result shows itself as text. [`Plan::sign`] signs what goes over the air, and checks it again
//! as a phone would.

mod back;
mod external;
mod manifest;
mod message;
mod plugin;
pub mod prompt;
mod refresh;
mod sign;
mod slip;
#[cfg(test)]
mod tests;
mod way_back;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use drip_code::{check, decode};
use drip_engine::release::{
    Feature, File, Key, Kind, Lack, List, MAX_FILE, MAX_NOTE_CHARS, Name, Shape, Signer, Type,
    Verify, Weight, accept, join, lacks, open, saved_changes, sha256,
};

pub use back::{Back, BackTo, Before, History, Sent, back, back_to_app};
pub use external::{SignKey, SignKind, SignerConfig, clean_error};
pub use manifest::{Manifest, covers, line_for};
pub use plugin::{Names, Permission, Plugin, asks_user, class_in, holds, outermost};
pub use prompt::{MIN_PASSPHRASE, Secret};
pub use refresh::{Refresh, refresh};
pub use sign::{Keys, ProtectStep, is_encrypted, verify};
pub use slip::{
    Air, AirBack, Known, Listed, MAX_SLIP, Refused, Slip, Took, Went, called, permission,
    signed_by, take, unsigned, went_by_air,
};

pub use way_back::{Leads, WaysBack, said as said_ways_back, sign_ways_back, ways_back};

/// What an app build brings from the store.
#[derive(Clone, Debug)]
pub struct App {
    /// Everything it can do, and the release that is inside it.
    pub list: List,
    /// The native half of each plugin and the engine itself, by what they contain. A repair that changes no feature only
    /// shows here.
    pub native: BTreeMap<String, Name>,
}

/// What `drip native` writes into the code of an app. It's another one when a native half changes, or the engine, or something that the
/// scripts can ask them for. The permissions aren't in it, because only the finished manifest has them.
pub fn mark(app: &App) -> String {
    let can = List {
        features: app.list.features.clone(),
        types: app.list.types.clone(),
        ..List::default()
    };
    let native = app.native.iter();
    let native: String = native.map(|(name, it)| format!("{name} {it}\n")).collect();
    let all = format!("{}\n{native}", can.short_name());
    format!("drip native {}", sha256(all.as_bytes()))
}

/// An app build from the store that somebody still uses.
#[derive(Clone, Debug)]
pub struct Build {
    pub number: u32,
    pub app: App,
    /// Extra release numbers placed into `release/app` for this build with `--inside` (sorted, none twice).
    pub insides: Vec<u64>,
}

/// What the compiler makes for one kind of build.
#[derive(Clone, Debug, Default)]
pub struct Made {
    /// Calls compatible with a shorter native signature, and the plugin providing each.
    pub extensions: BTreeMap<Feature, String>,
    /// Only what the scripts use. Everything about the release itself is filled in here.
    pub list: List,
    pub modules: Vec<Vec<u8>>,
    /// Raw bytes of pictures in `list.air_assets`, keyed by SHA-256.
    pub air_assets: BTreeMap<Name, Vec<u8>>,
    /// Extra detail (one plain sentence with file:line:col and fix) for a missing or changed feature.
    pub lack_notes: BTreeMap<Feature, String>,
    /// Set when the build can't run all of the app. Without `modules`, no part of it fits either.
    pub part: Option<Part>,
}

/// What a build gets that can't run all of the app: its new files, together with older ones.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Part {
    /// The release that the older files are from.
    pub from: u64,
    /// The older files, each with the reason.
    pub files: Vec<String>,
    /// What this build can't do.
    pub lacks: Vec<String>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Release {
    pub list: List,
    pub modules: BTreeMap<Name, Vec<u8>>,
    /// Raw bytes of pictures in `list.air_assets`, keyed by SHA-256 (served plain, never gzipped).
    pub air_assets: BTreeMap<Name, Vec<u8>>,
}

/// Builds that can do the same things, and so get the same release.
#[derive(Clone, PartialEq, Debug)]
pub struct Group {
    pub builds: Vec<u32>,
    pub short_name: String,
    pub way: Way,
    /// Set when these builds get only a part of the app.
    pub part: Option<Part>,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Way {
    /// Over the air.
    Air(Box<Release>),
    /// They have all of it already.
    Nothing,
    /// These builds can't run it, for these reasons. They keep what they have until their users update the app.
    Store(Vec<String>),
}

/// A new app build is needed.
#[derive(Clone, PartialEq, Debug)]
pub struct Store {
    pub build: u32,
    pub why: Vec<String>,
    /// Goes inside the app, so it needs no signature.
    pub inside: Release,
}

/// What whoever makes a release says about it.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct About {
    pub weight: Weight,
    pub notes: BTreeMap<String, String>,
    /// Saved values that a bad release got wrong: by name, the first and the last of those releases. Phones put back what was there before.
    pub restore: BTreeMap<String, (u64, u64)>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Plan {
    pub number: u64,
    /// For people, such as `42.3`: the newest app build, and how many releases came after it.
    pub version: String,
    pub about: About,
    pub groups: Vec<Group>,
    pub store: Option<Store>,
    /// True when no store build is required, but the engine changed relative to the newest build.
    pub newer_engine: bool,
    /// Web addresses that some build may ask from now on, and couldn't before.
    pub new_hosts: BTreeSet<String>,
}

/// Decides what goes over the air and whether the store is needed. `now` is the app as it would be built now, with the
/// first key that counts now, `past` is every release ever sent, `made_at` is the time in seconds since 1970, and `make`
/// compiles the scripts for a build that can do what is in the list, and gets the name of such builds for its messages. An
/// error stops everything, and each line of it is one reason.
pub fn plan(
    builds: &[Build],
    now: &App,
    past: &[List],
    history: &History,
    made_at: u64,
    about: &About,
    mut make: impl FnMut(&List, &str) -> Result<Made, String>,
) -> Result<Plan, Vec<String>> {
    let inside = builds.iter().map(|build| &build.app.list);
    let old: Vec<&List> = inside.chain(past).collect();
    let next = next(&now.list.app, &now.list.key, &old, history, made_at, about)?;
    let number = next.number;
    let short_names = short_names(builds);
    // `newest` is the newest build that gets it.
    let finish = |can: &List, mut made: Made, newest: u32| {
        let extensions = std::mem::take(&mut made.extensions);
        let lack_notes = std::mem::take(&mut made.lack_notes);
        let list = List {
            made_for: can.short_name(),
            ..next.clone()
        };
        let release = Release::new(made, list)?;
        // Every one, not only the last: a phone can still hold what an old release saved.
        let mut changes = BTreeMap::new();
        let phones_had = builds
            .iter()
            .filter(|build| build.number <= newest)
            .map(|build| &build.app.list)
            .chain(past.iter().filter(|it| ran_on(it, newest, &short_names)));
        for list in phones_had {
            for why in saved_changes(list, &release.list) {
                changes.insert(why, list.number);
            }
        }
        if changes.is_empty() {
            return Ok((release, lack_notes, extensions));
        }
        let changes = changes.into_iter();
        Err(changes
            .map(|(why, number)| {
                let list = old.iter().find(|list| list.number == number);
                let name = release.list.saved.keys().find(|name| is_about(&why, name));
                let fix = match (list, name) {
                    (Some(list), Some(name)) => message::other_type(name, list, &release.list),
                    _ => String::new(),
                };
                format!("saved {why}, unlike in release {number}. {fix}")
            })
            .collect::<Vec<_>>())
    };

    let mut groups = Vec::new();
    let mut new_hosts = BTreeSet::new();
    let now_code = code_of(&now.list);
    let newest = builds.iter().max_by_key(|build| build.number);
    let mut prefixes = BTreeMap::new();
    for (short_name, same) in alike(builds) {
        if now_code.is_some() && code_of(&same[0].app.list) != now_code {
            groups.push(Group {
                builds: same.iter().map(|build| build.number).collect(),
                short_name,
                way: Way::Store(vec![OLDER_FORMAT.into()]),
                part: None,
            });
            continue;
        }
        let numbers: Vec<u32> = same.iter().map(|build| build.number).collect();
        let made = make(&same[0].app.list, &message::builds(numbers.iter().copied()));
        let mut made = made.map_err(|why| vec![why])?;
        let part = made.part.take();
        if let Some(part) = &part
            && made.modules.is_empty()
        {
            groups.push(Group {
                builds: numbers,
                short_name,
                way: Way::Store(part.lacks.clone()),
                part: None,
            });
            continue;
        }
        let highest = numbers.iter().copied().max().unwrap_or(0);
        let (release, lack_notes, extensions) = finish(&same[0].app.list, made, highest)?;
        if newest.is_some_and(|last| same.iter().any(|b| b.number == last.number)) {
            prefixes = extensions;
        }
        let has: Vec<&List> = same
            .iter()
            .map(|build| runs(build, past, history))
            .collect();
        let lacks = lacks(&same[0].app.list, &release.list);
        let way = if !lacks.is_empty() {
            Way::Store(
                lacks
                    .iter()
                    .map(|lack| match lack {
                        Lack::Missing(feature) => lack_notes
                            .get(feature)
                            .cloned()
                            .unwrap_or_else(|| lack.to_string()),
                        Lack::Changed(feature) => lack_notes
                            .get(feature)
                            .map(|note| note.replacen(" is missing", " works differently", 1))
                            .unwrap_or_else(|| lack.to_string()),
                        _ => lack.to_string(),
                    })
                    .collect(),
            )
        } else if same.iter().zip(&has).all(|(build, list)| {
            if list.to_app {
                let inside = &build.app.list;
                let matches = |other: &List| {
                    other.files == release.list.files
                        && other.air_assets == release.list.air_assets
                        && other.exports == release.list.exports
                        && other.hosts == release.list.hosts
                        && other.saved == release.list.saved
                        && other.gone == release.list.gone
                        && other.key == release.list.key
                };
                list.restore == release.list.restore
                    && matches(inside)
                    && build.insides.iter().all(|&num| {
                        past.iter()
                            .find(|it| it.number == num && it.made_for == short_name && !it.to_app)
                            .is_some_and(matches)
                    })
            } else {
                same_content(list, &release.list)
            }
        }) {
            Way::Nothing
        } else {
            for list in has {
                new_hosts.extend(release.list.hosts.difference(&list.hosts).cloned());
            }
            Way::Air(release.into())
        };
        groups.push(Group {
            builds: numbers,
            short_name,
            way,
            part,
        });
    }
    groups.sort_by(|a, b| a.builds.cmp(&b.builds));

    let highest = newest
        .map_or(0, |build| build.number)
        .max(history.highest_build());
    let mut why = newest.map_or_else(
        || {
            vec![if highest == 0 {
                "no build is in the store yet".to_string()
            } else {
                "no app build is left in release/builds".to_string()
            }]
        },
        |newest| differences(&newest.app, now, &prefixes),
    );
    if why.is_empty()
        && let Some(newest) = newest
        && let Some(group) = groups.iter().find(|g| g.builds.contains(&newest.number))
        && let Some(reasons) = match (&group.way, &group.part) {
            (Way::Store(reasons), _) => Some(reasons),
            (_, part) => part.as_ref().map(|it| &it.lacks),
        }
    {
        let has_engine_upgrade = newest.app.native.get("engine") != now.native.get("engine")
            || lacks(&newest.app.list, &now.list)
                .iter()
                .any(|lack| match lack {
                    Lack::Missing(f) | Lack::Changed(f) => is_engine_feature(f),
                    Lack::Permission(_) => false,
                });
        if has_engine_upgrade || !prefixes.is_empty() {
            why = reasons.clone();
        }
    }
    let mut store = None;
    if !why.is_empty() {
        let made = make(&now.list, "the new build").map_err(|why| vec![why])?;
        let (inside, _, _) = finish(&now.list, made, u32::MAX)?;
        let lacks = lacks(&now.list, &inside.list);
        if !lacks.is_empty() {
            return Err(lacks
                .iter()
                .map(|lack| format!("in the new build {lack}"))
                .collect());
        }
        let before = newest.map(|build| &runs(build, past, history).hosts);
        let fresh = inside.list.hosts.iter();
        new_hosts.extend(
            fresh
                .filter(|h| !before.is_some_and(|b| b.contains(*h)))
                .cloned(),
        );
        let build = highest
            .checked_add(1)
            .ok_or_else(|| vec!["there is no higher build number left".to_string()])?;
        store = Some(Store { build, why, inside });
    }
    let newer_engine = store.is_none()
        && newest.is_some_and(|newest| {
            newest.app.native.get("engine") != now.native.get("engine")
                || lacks(&newest.app.list, &now.list)
                    .iter()
                    .any(|lack| match lack {
                        Lack::Missing(f) | Lack::Changed(f) => is_engine_feature(f),
                        Lack::Permission(_) => false,
                    })
        });
    let version = match (&store, newest) {
        (Some(store), _) => format!("{}.0", store.build),
        (None, Some(newest)) => version_with(newest, history, number),
        (None, None) => unreachable!("without a build, the store needs one"),
    };
    Ok(Plan {
        number,
        version,
        about: about.clone(),
        groups,
        store,
        newer_engine,
        new_hosts,
    })
}

/// What [`plan_preview`] returns: the release plan for existing builds, plus any saved-value
/// additions, type changes or `gone` names compared to non-preview releases.
#[derive(Clone, PartialEq, Debug)]
pub struct PreviewPlan {
    pub plan: Plan,
    /// Lines describing saved-value changes relative to non-preview releases. Empty means safe
    /// without `--allow-saved`.
    pub saved_changes: Vec<String>,
}

/// Plans a preview release for every active build group that can run it over the air.
/// Never produces a store build, always emits `Way::Air` for compatible builds (even when code
/// matches `main`), checks `saved_changes` against all releases (including prior `--allow-saved`
/// previews), and reports any saved additions, type changes or `gone` names relative to
/// non-preview releases in [`PreviewPlan::saved_changes`].
#[allow(clippy::too_many_arguments)]
pub fn plan_preview(
    builds: &[Build],
    now: &App,
    past: &[List],
    history: &History,
    in_source: &List,
    slug: &str,
    made_at: u64,
    about: &About,
    mut make: impl FnMut(&List, &str) -> Result<Made, String>,
) -> Result<PreviewPlan, Vec<String>> {
    let newest = builds
        .iter()
        .max_by_key(|build| build.number)
        .ok_or_else(|| {
            vec![
                "No app build is in `release/builds` yet. Ship a release with `drip release` first"
                    .into(),
            ]
        })?;
    let inside = builds.iter().map(|build| &build.app.list);
    let old: Vec<&List> = inside.clone().chain(past).collect();
    let non_preview_old: Vec<&List> = inside
        .chain(past.iter().filter(|it| !history.is_preview(it.number)))
        .collect();
    let next = next(&now.list.app, &now.list.key, &old, history, made_at, about)?;
    let number = next.number;
    let now_code = code_of(&now.list);
    let mut groups = Vec::new();
    let mut new_hosts = BTreeSet::new();
    let mut air_lists = Vec::new();

    for (short_name, same) in alike(builds) {
        if now_code.is_some() && code_of(&same[0].app.list) != now_code {
            groups.push(Group {
                builds: same.iter().map(|build| build.number).collect(),
                short_name,
                way: Way::Store(vec![OLDER_FORMAT.into()]),
                part: None,
            });
            continue;
        }
        let numbers = same.iter().map(|build| build.number);
        let mut made =
            make(&same[0].app.list, &message::builds(numbers)).map_err(|why| vec![why])?;
        let lack_notes = std::mem::take(&mut made.lack_notes);
        let list = List {
            made_for: same[0].app.list.short_name(),
            preview: Some(slug.into()),
            ..next.clone()
        };
        let release = Release::new(made, list)?;
        let mut changes = BTreeMap::new();
        for list in &old {
            for why in saved_changes(list, &release.list) {
                changes.insert(why, list.number);
            }
        }
        if !changes.is_empty() {
            return Err(changes
                .into_iter()
                .map(|(why, number)| {
                    let list = old.iter().find(|list| list.number == number);
                    let name = release.list.saved.keys().find(|name| is_about(&why, name));
                    let fix = match (list, name) {
                        (Some(list), Some(name)) => message::other_type(name, list, &release.list),
                        _ => String::new(),
                    };
                    format!("saved {why}, unlike in release {number}. {fix}")
                })
                .collect());
        }
        let has: Vec<&List> = same
            .iter()
            .map(|build| runs(build, past, history))
            .collect();
        let lacks = lacks(&same[0].app.list, &release.list);
        let way = if !lacks.is_empty() {
            Way::Store(
                lacks
                    .iter()
                    .map(|lack| match lack {
                        Lack::Missing(feature) => lack_notes
                            .get(feature)
                            .cloned()
                            .unwrap_or_else(|| lack.to_string()),
                        Lack::Changed(feature) => lack_notes
                            .get(feature)
                            .map(|note| note.replacen(" is missing", " works differently", 1))
                            .unwrap_or_else(|| lack.to_string()),
                        _ => lack.to_string(),
                    })
                    .collect(),
            )
        } else {
            for list in has {
                new_hosts.extend(release.list.hosts.difference(&list.hosts).cloned());
            }
            air_lists.push(release.list.clone());
            Way::Air(release.into())
        };
        groups.push(Group {
            builds: same.iter().map(|build| build.number).collect(),
            short_name,
            way,
            part: None,
        });
    }
    groups.sort_by(|a, b| a.builds.cmp(&b.builds));
    let preview_saved = preview_saved_changes(in_source, &air_lists, &non_preview_old);
    let version = version_with(newest, history, number);
    Ok(PreviewPlan {
        plan: Plan {
            number,
            version,
            about: about.clone(),
            groups,
            store: None,
            newer_engine: false,
            new_hosts,
        },
        saved_changes: preview_saved,
    })
}

/// Checks whether a preview adds a saved value, changes a saved value's type or shape compared to
/// non-preview releases, or marks any saved value as `gone`.
fn preview_saved_changes(
    in_source: &List,
    air_lists: &[List],
    non_preview_old: &[&List],
) -> Vec<String> {
    let mut found = BTreeSet::new();
    for list in air_lists {
        for name in &list.gone {
            found.insert(format!("`{name}` is marked gone"));
        }
    }
    // Newest non-preview definition of each saved value (excluding names only kept as `gone`).
    let mut latest_old: BTreeMap<&String, (&List, &Type)> = BTreeMap::new();
    for list in non_preview_old {
        for (name, ty) in own(list) {
            let entry = latest_old.entry(name).or_insert((list, ty));
            if list.number >= entry.0.number {
                *entry = (list, ty);
            }
        }
    }
    let check_list = |current: &List, found: &mut BTreeSet<String>| {
        for (name, ty) in own(current) {
            let Some((old_list, old_ty)) = latest_old.get(name) else {
                found.insert(format!("`{name}` is new"));
                continue;
            };
            let mut seen = BTreeSet::new();
            if !same_saved_type(ty, &current.types, old_ty, &old_list.types, &mut seen) {
                found.insert(format!("`{name}` differs from release {}", old_list.number));
            }
        }
    };
    check_list(in_source, &mut found);
    for list in air_lists {
        check_list(list, &mut found);
    }
    found.into_iter().collect()
}

/// Strict structural equality of two saved types and every reachable named shape (including
/// defaults, fields, enum cases and `private` wrappers).
fn same_saved_type(
    a: &Type,
    a_types: &BTreeMap<String, Shape>,
    b: &Type,
    b_types: &BTreeMap<String, Shape>,
    seen: &mut BTreeSet<(String, String)>,
) -> bool {
    match (a, b) {
        (Type::Nil, Type::Nil)
        | (Type::Int, Type::Int)
        | (Type::Num, Type::Num)
        | (Type::Bool, Type::Bool)
        | (Type::Text, Type::Text)
        | (Type::Duration, Type::Duration)
        | (Type::Time, Type::Time)
        | (Type::Date, Type::Date) => true,
        (Type::List(x), Type::List(y))
        | (Type::Opt(x), Type::Opt(y))
        | (Type::Private(x), Type::Private(y)) => same_saved_type(x, a_types, y, b_types, seen),
        (Type::Map(k1, v1), Type::Map(k2, v2)) | (Type::Fail(k1, v1), Type::Fail(k2, v2)) => {
            same_saved_type(k1, a_types, k2, b_types, seen)
                && same_saved_type(v1, a_types, v2, b_types, seen)
        }
        (Type::Func(a_in, a_out), Type::Func(b_in, b_out)) => {
            a_in.len() == b_in.len()
                && a_in
                    .iter()
                    .zip(b_in)
                    .all(|(x, y)| same_saved_type(x, a_types, y, b_types, seen))
                && same_saved_type(a_out, a_types, b_out, b_types, seen)
        }
        (Type::Named(na), Type::Named(nb)) => {
            if !seen.insert((na.clone(), nb.clone())) {
                return true;
            }
            match (a_types.get(na), b_types.get(nb)) {
                (Some(Shape::Handle), Some(Shape::Handle)) => na == nb,
                (Some(Shape::New(x)), Some(Shape::New(y))) => {
                    same_saved_type(x, a_types, y, b_types, seen)
                }
                (Some(Shape::Record(fa)), Some(Shape::Record(fb))) => {
                    fa.len() == fb.len()
                        && fa.iter().zip(fb).all(|(x, y)| {
                            x.name == y.name
                                && x.default == y.default
                                && same_saved_type(&x.ty, a_types, &y.ty, b_types, seen)
                        })
                }
                (Some(Shape::Enum(ca)), Some(Shape::Enum(cb))) => {
                    ca.len() == cb.len()
                        && ca.iter().zip(cb).all(|((na, va), (nb, vb))| {
                            na == nb
                                && va.len() == vb.len()
                                && va
                                    .iter()
                                    .zip(vb)
                                    .all(|(u, v)| same_saved_type(u, a_types, v, b_types, seen))
                        })
                }
                _ => false,
            }
        }
        _ => false,
    }
}

/// What every list of the next release has in common.
fn next(
    app: &str,
    key: &Key,
    old: &[&List],
    history: &History,
    made_at: u64,
    about: &About,
) -> Result<List, Vec<String>> {
    // The list refuses these too, but can't say which note it is.
    for (lang, note) in &about.notes {
        let chars = note.chars().count();
        if chars == 0 || chars > MAX_NOTE_CHARS || note.contains(char::is_control) {
            return Err(vec![format!(
                "the note for `{lang}` has {chars} characters. It has to be one line of 1 to {MAX_NOTE_CHARS}"
            )]);
        }
    }
    if let Some(other) = old.iter().find(|list| list.app != app) {
        return Err(vec![format!("{} is another app than {app}", other.app)]);
    }
    let last = old.iter().map(|list| list.number).max().unwrap_or(0);
    let number = last
        .checked_add(1)
        .ok_or(vec!["there is no higher number left".to_string()])?;
    let newest_with = |weight, at: fn(&List) -> u64| {
        if about.weight >= weight {
            return number;
        }
        old.iter()
            .filter(|list| !history.is_preview(list.number))
            .map(|list| at(list))
            .max()
            .unwrap_or(0)
    };
    Ok(List {
        app: app.into(),
        number,
        made_at,
        key: key.clone(),
        important_at: newest_with(Weight::Important, |list| list.important_at),
        urgent_at: newest_with(Weight::Urgent, |list| list.urgent_at),
        notes: about.notes.clone(),
        restore: about.restore.clone(),
        ..List::default()
    })
}

/// `42.3`, for a release without a new app build.
pub fn version(newest: &Build, number: u64) -> String {
    format!("{}.{}", newest.number, number - newest.app.list.number)
}

/// `42.3`, for a release without a new app build. Uses the highest build ever given so taking the
/// newest build out of `release/builds` never makes versions go backwards or collide.
pub fn version_with(newest: &Build, history: &History, number: u64) -> String {
    if let Some((build, base, max_patch)) = history.highest_build_info()
        && build > newest.number
    {
        let patch = number.saturating_sub(base).max(max_patch + 1);
        return format!("{build}.{patch}");
    }
    version(newest, number)
}

/// What a build runs now, if it's up to date. Previews never count as what phones run.
pub fn runs<'a>(build: &'a Build, past: &'a [List], history: &History) -> &'a List {
    let inside = &build.app.list;
    let short_name = inside.short_name();
    let sent = past
        .iter()
        .filter(|past| past.made_for == short_name && !history.is_preview(past.number));
    let sent = sent.max_by_key(|list| list.number);
    sent.filter(|sent| sent.number > inside.number)
        .unwrap_or(inside)
}

/// `2026-12-24 09:30 UTC`, from seconds since 1970. Two releases of one day have to look different.
pub fn when(seconds: u64) -> String {
    let (days, rest) = (seconds / 86_400, seconds % 86_400);
    // Counted from 1 March of the year 0, so that a leap day is the last of its year. 400 years always have the same days.
    let days = days + 719_468;
    let (ages, day) = (days / 146_097, days % 146_097);
    let year = (day - day / 1_460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let day = day - (153 * month + 2) / 5 + 1;
    let (month, next) = if month < 10 {
        (month + 3, 0)
    } else {
        (month - 9, 1)
    };
    let year = ages * 400 + year + next;
    let (hour, minute) = (rest / 3_600, rest % 3_600 / 60);
    format!("{year}-{month:02}-{day:02} {hour:02}:{minute:02} UTC")
}

/// The builds that get the same release, by their short name.
fn alike(builds: &[Build]) -> BTreeMap<String, Vec<&Build>> {
    let mut all: BTreeMap<String, Vec<&Build>> = BTreeMap::new();
    for build in builds {
        let short_name = build.app.list.short_name();
        all.entry(short_name).or_default().push(build);
    }
    for same in all.values_mut() {
        same.sort_by_key(|build| build.number);
    }
    all
}

/// The builds with each short name.
fn short_names(builds: &[Build]) -> BTreeMap<String, Vec<u32>> {
    let all = alike(builds).into_iter();
    all.map(|(name, same)| (name, same.iter().map(|it| it.number).collect()))
        .collect()
}

/// Whether a phone that has build `newest` now can have run this release. No phone goes back to an older build, so what only newer ones
/// got was never on it.
fn ran_on(list: &List, newest: u32, short_names: &BTreeMap<String, Vec<u32>>) -> bool {
    let builds = short_names.get(&list.made_for);
    builds.is_none_or(|all| all.iter().any(|it| *it <= newest))
}

/// Whether this line of [`saved_changes`] is about the value with this name.
fn is_about(why: &str, name: &str) -> bool {
    why.strip_prefix(name).is_some_and(|it| it.starts_with(':'))
}

impl Release {
    /// `about` has everything that the compiler doesn't know.
    fn new(made: Made, about: List) -> Result<Self, Vec<String>> {
        let mut list = List {
            exports: made.list.exports,
            types: made.list.types,
            features: made.list.features,
            saved: made.list.saved,
            gone: made.list.gone,
            hosts: made.list.hosts,
            permissions: made.list.permissions,
            air_assets: made.list.air_assets,
            ..about
        };
        list.keep_saved();
        let mut modules = BTreeMap::new();
        for (at, bytes) in made.modules.into_iter().enumerate() {
            let wrong = |why: &str| vec![format!("module {at} can't be sent: {why}")];
            let size = u32::try_from(bytes.len())
                .ok()
                .filter(|size| *size <= MAX_FILE);
            let size = size.ok_or_else(|| wrong("it's too large"))?;
            let checked = decode(&bytes).and_then(check);
            checked.map_err(|refused| wrong(refused.why))?;
            let name = sha256(&bytes);
            list.files.push(File { name, size });
            modules.insert(name, bytes);
        }
        let mut air_assets = BTreeMap::new();
        for (path, asset) in &list.air_assets {
            let bytes = made.air_assets.get(&asset.name).ok_or_else(|| {
                vec![format!(
                    "picture `{path}` can't be sent: its bytes are missing"
                )]
            })?;
            if bytes.len() != asset.size as usize || sha256(bytes) != asset.name {
                return Err(vec![format!(
                    "picture `{path}` can't be sent: its bytes don't match its SHA-256"
                )]);
            }
            air_assets.insert(asset.name, bytes.clone());
        }
        let encoded = list.encode();
        encoded.map_err(|why| vec![format!("the list of the release: {why}")])?;
        Ok(Release {
            list,
            modules,
            air_assets,
        })
    }
}

/// The values that a release has under a name of its own, and not only under one from before.
fn own(list: &List) -> impl Iterator<Item = (&String, &Type)> {
    let all = list.saved.iter();
    all.filter(|(name, _)| !list.gone.contains(*name))
}

/// A message for each `was` with an older name before a newer one: a phone that has both would take the older value. `names` has all names
/// of one `saved`, the present one first.
pub fn swapped<'a>(
    names: impl Iterator<Item = &'a Vec<String>>,
    old: impl Iterator<Item = &'a List>,
) -> Vec<String> {
    let mut releases: BTreeMap<u64, BTreeSet<&String>> = BTreeMap::new();
    for list in old {
        let all = releases.entry(list.number).or_default();
        all.extend(own(list).map(|it| it.0));
    }
    let mut out = vec![];
    for names in names {
        // A release can have an older name for the builds that got only a part of it. It counts for the newest name that it has.
        let mut last: BTreeMap<&String, u64> = BTreeMap::new();
        for (number, all) in &releases {
            if let Some(name) = names.iter().find(|it| all.contains(it)) {
                last.insert(name, *number);
            }
        }
        let known = names[1..]
            .iter()
            .filter_map(|name| last.get_key_value(name));
        let known: Vec<_> = known.collect();
        let wrong = known.windows(2).find(|two| two[0].1 < two[1].1);
        out.extend(wrong.map(|two| message::swapped(&names[0], two[0].0, two[1].0)));
    }
    out
}

/// A line for each name in a `was` that some older release has, with how long it has to stay. `names` and `moved` are as for [`swapped`] and
/// [`lost`], and `number` is the release that is made now.
pub fn stays<'a>(
    names: impl Iterator<Item = &'a Vec<String>>,
    old: impl Iterator<Item = &'a List>,
    moved: &BTreeMap<String, BTreeMap<String, u64>>,
    number: u64,
) -> String {
    let known: BTreeSet<&String> = old.flat_map(own).map(|it| it.0).collect();
    let mut out = String::new();
    for names in names {
        for (at, name) in names.iter().enumerate().skip(1) {
            if !known.contains(name) {
                continue;
            }
            // Whoever opened a release with one of the later names has the value there.
            let since = |new| moved.get(name)?.get(new).copied();
            let since = names[..at].iter().filter_map(since).min();
            out += &message::stays(name, &names[0], since.unwrap_or(number));
        }
    }
    out
}

/// A message for each `saved` that an older release has and the source hasn't any more, unless it's in `may_go`. `now` has all that is in
/// the source. What the phone kept under such a name is never read again. `moved` has other names that started with an old one, each with
/// its first release.
pub fn lost<'a>(
    now: &List,
    old: impl Iterator<Item = &'a List>,
    may_go: &BTreeSet<String>,
    moved: &BTreeMap<String, BTreeMap<String, u64>>,
) -> Vec<String> {
    // The newest that has it.
    let mut before: BTreeMap<&String, (&List, &Type)> = BTreeMap::new();
    for list in old {
        for (name, ty) in own(list) {
            let last = before.entry(name).or_insert((list, ty));
            if list.number >= last.0.number {
                *last = (list, ty);
            }
        }
    }
    let fresh = now.saved.iter().filter(|it| !before.contains_key(it.0));
    let fresh: Vec<(&String, &Type)> = fresh.collect();
    let gone = before
        .iter()
        .filter(|(name, _)| !now.saved.contains_key(**name) && !may_go.contains(**name));
    gone.map(|(name, (old, ty))| {
        let new = moved.get(*name).into_iter().flatten();
        let new = new.filter(|(new, _)| now.saved.contains_key(*new));
        if let Some((new, since)) = new.min_by_key(|it| it.1) {
            return message::moved(name, new, *since);
        }
        let same = fresh
            .iter()
            .filter(|it| it.1 == *ty && message::is_same_type(ty, old, now));
        message::lost(name, ty, old, now, same.map(|it| it.0), !fresh.is_empty())
    })
    .collect()
}

/// The names that some older release has and that may leave the phone: those in `may_go`, without what is `there`, in the source.
pub fn gone<'a>(
    there: &BTreeSet<String>,
    old: impl Iterator<Item = &'a List>,
    may_go: &BTreeSet<String>,
) -> BTreeSet<String> {
    let names = old.flat_map(own).map(|it| it.0);
    let gone = names.filter(|name| may_go.contains(*name) && !there.contains(*name));
    gone.cloned().collect()
}

/// The same scripts, signed with the same key. What a build can do isn't compared, because its list says more than its
/// scripts use.
pub fn same_content(a: &List, b: &List) -> bool {
    a.to_app == b.to_app
        && a.files == b.files
        && a.air_assets == b.air_assets
        && a.exports == b.exports
        && a.hosts == b.hosts
        && a.saved == b.saved
        && a.gone == b.gone
        && a.restore == b.restore
        && a.key == b.key
}

/// Plain sentence for builds whose module format differs from the current compiler's.
pub(crate) const OLDER_FORMAT: &str =
    "an older Drip is inside, so only a new app from the store helps";

pub(crate) fn code_of(list: &List) -> Option<&str> {
    list.features
        .keys()
        .find(|f| f.kind == Kind::Code)
        .map(|f| f.name.as_str())
}

/// Whether a feature comes with Drip and not with a plugin or a file of the app. The effects of the language have no file in front.
fn is_engine_feature(feature: &Feature) -> bool {
    match feature.kind {
        Kind::Code | Kind::Engine => true,
        Kind::Effect | Kind::Part | Kind::Event | Kind::Tell => {
            feature.name.starts_with(|it: char| it.is_ascii_uppercase())
        }
        Kind::Asset | Kind::Android | Kind::Extends => false,
    }
}

/// Why `new` has to go to the store when `old` is there. Engine-only changes do not force a store
/// build unless the release itself uses a capability that `old` lacks.
fn differences(old: &App, new: &App, prefixes: &BTreeMap<Feature, String>) -> Vec<String> {
    let half = |name: &str| match name {
        "engine" => "the engine".to_string(),
        name => format!("the native half of {name}"),
    };
    let same_assets = || {
        old.list
            .features
            .keys()
            .filter(|it| it.kind == Kind::Asset)
            .eq(new.list.features.keys().filter(|it| it.kind == Kind::Asset))
    };
    let mut out = Vec::new();
    for (name, contents) in &new.native {
        if name == "engine" {
            continue;
        }
        if name == "assets" {
            // Adding or removing a file is already named below; report here only when existing file bytes changed.
            if old
                .native
                .get("assets")
                .is_some_and(|before| before != contents)
                && same_assets()
            {
                out.push("the files of the app changed".into());
            }
            continue;
        }
        match old.native.get(name) {
            None => out.push(format!("{} is new", half(name))),
            Some(before) if before != contents && !prefixes.values().any(|p| p == name) => {
                out.push(format!("{} changed", half(name)))
            }
            Some(_) => {}
        }
    }
    if old.list.key != new.list.key {
        out.push("the first key is new".into());
    }
    let gone = old
        .native
        .keys()
        .filter(|name| *name != "assets" && *name != "engine" && !new.native.contains_key(*name));
    out.extend(gone.map(|name| format!("{} is gone", half(name))));
    out.extend(
        lacks(&old.list, &new.list)
            .iter()
            .filter_map(|lack| match lack {
                Lack::Missing(feature) if is_engine_feature(feature) => None,
                Lack::Changed(feature)
                    if is_engine_feature(feature) || prefixes.contains_key(feature) =>
                {
                    None
                }
                Lack::Missing(feature) => Some(format!("{feature} is new")),
                Lack::Changed(feature) => Some(format!("{feature} looks different")),
                Lack::Permission(name) => Some(format!("the permission {name} is new")),
            }),
    );
    out.extend(
        lacks(&new.list, &old.list)
            .iter()
            .filter_map(|lack| match lack {
                Lack::Missing(feature) if is_engine_feature(feature) => None,
                Lack::Missing(feature) => Some(format!("{feature} is gone")),
                Lack::Changed(_) => None,
                Lack::Permission(name) => Some(format!("the permission {name} is gone")),
            }),
    );
    out
}

/// What the server gives to builds with this short name, next to the modules.
#[derive(Clone, Debug)]
pub struct Signed {
    pub short_name: String,
    pub bytes: Vec<u8>,
}

impl Plan {
    /// Signs each release that goes over the air with the first key. Every release is read and checked again, as a phone
    /// does, so a wrong key or a damaged one shows here.
    pub fn sign(&self, keys: &Keys, builds: &[Build]) -> Result<Vec<Signed>, String> {
        self.sign_with(keys, None, Signer::First, builds)
    }

    /// Signs the release that brings a new first key. `second` is the private half of the second key,
    /// or `None` when `--sign-second-cmd` / `DRIP_SIGN_SECOND_CMD` is configured.
    /// Only builds that came with an older first key get it.
    pub fn sign_new_key(
        &self,
        keys: &Keys,
        second: Option<&Path>,
        builds: &[Build],
    ) -> Result<Vec<Signed>, String> {
        self.sign_with(keys, second, Signer::Second, builds)
    }

    fn sign_with(
        &self,
        keys: &Keys,
        second_path: Option<&Path>,
        by: Signer,
        builds: &[Build],
    ) -> Result<Vec<Signed>, String> {
        let second = keys.second_public()?;
        let verify: Box<Verify> = Box::new(sign::verify);
        let sign_key = match by {
            Signer::First => SignKey::First,
            Signer::Second => SignKey::Second,
        };
        let mut out = Vec::new();
        for group in &self.groups {
            let Way::Air(release) = &group.way else {
                continue;
            };
            let key = &release.list.key;
            let ours = |build: &&Build| {
                let has_key = build.app.list.key.turn >= key.turn;
                group.builds.contains(&build.number) && (by == Signer::First || !has_key)
            };
            let ours: Vec<&Build> = builds.iter().filter(ours).collect();
            if ours.is_empty() {
                continue;
            }
            let expected_public = match by {
                Signer::First => &key.public,
                Signer::Second => &second,
            };
            let list = release.list.encode()?;
            let sig = keys.sign_raw_for(
                SignKind::List,
                &release.list.app,
                sign_key,
                second_path,
                expected_public,
                &list,
            )?;
            let bytes = join(&sig, &list);
            for build in ours {
                let inside = &build.app.list;
                // A phone with an older build takes the first key only after the release that brought it.
                let counts = if by == Signer::First {
                    key
                } else {
                    &inside.key
                };
                let read = open(&bytes, &counts.public, &second, &*verify);
                let (signer, _, read) = read.map_err(|error| error.to_string())?;
                accept(inside, inside, counts, signer, &read)
                    .map_err(|error| format!("build {} would refuse it: {error}", build.number))?;
            }
            out.push(Signed {
                short_name: group.short_name.clone(),
                bytes,
            });
        }
        Ok(out)
    }
}
