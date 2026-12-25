//! Makes releases on the developer's computer: which app build gets what, whether the store is needed and why, and the
//! signature. `docs/release.md` has the rules. The compiler and the command `drip release` come on top of this.
//!
//! [`plan`] decides, and its result shows itself as text. [`Plan::sign`] signs what goes over the air, and checks it again
//! as a phone would.

mod manifest;
mod message;
mod plugin;
mod sign;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use drip_code::{check, decode};
use drip_engine::release::{
    Feature, File, Kind, Lack, List, MAX_FILE, MAX_NOTE_CHARS, MAX_NOTES, Name, Signer, Type,
    Verify, Weight, accept, join, lacks, open, saved_changes, sha256,
};

pub use manifest::{Manifest, covers, line_for};
pub use plugin::{Permission, Plugin, asks_user};
pub use sign::{Keys, verify};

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
}

/// What the compiler makes for one kind of build.
#[derive(Clone, Debug)]
pub struct Made {
    /// Only what the scripts use. Everything about the release itself is filled in here.
    pub list: List,
    pub modules: Vec<Vec<u8>>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Release {
    pub list: List,
    pub modules: BTreeMap<Name, Vec<u8>>,
}

/// Builds that can do the same things, and so get the same release.
#[derive(Clone, PartialEq, Debug)]
pub struct Group {
    pub builds: Vec<u32>,
    pub short_name: String,
    pub way: Way,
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

/// Optional weight and localized short notes for a release.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct About {
    pub weight: Weight,
    pub notes: BTreeMap<String, String>,
}

/// Whether an app build understands version 2 release lists (weight and notes).
pub fn supports_v2(build: &List) -> bool {
    build.features.contains_key(&Feature {
        kind: Kind::Effect,
        name: "Updates.check".into(),
    })
}

#[derive(Clone, PartialEq, Debug)]
pub struct Plan {
    pub number: u64,
    /// For people, such as `42.3`: the newest app build, and how many releases came after it.
    pub version: String,
    pub weight: Weight,
    pub notes: BTreeMap<String, String>,
    pub groups: Vec<Group>,
    pub store: Option<Store>,
    /// Web addresses that some build may ask from now on, and couldn't before.
    pub new_hosts: BTreeSet<String>,
}

/// Decides what goes over the air and whether the store is needed, with default weight and no notes.
pub fn plan(
    builds: &[Build],
    now: &App,
    past: &[List],
    made_at: u64,
    make: impl FnMut(&List, &str) -> Result<Made, String>,
) -> Result<Plan, Vec<String>> {
    plan_about(builds, now, past, made_at, &About::default(), make)
}

/// Decides what goes over the air and whether the store is needed. `now` is the app as it would be built now, with the
/// first key that counts now, `past` is every release ever sent, `made_at` is the time in seconds since 1970, `about` carries the
/// release's weight and optional notes, and `make` compiles the scripts for a build that can do what is in the list, and gets the
/// name of such builds for its messages. An error stops everything, and each line of it is one reason.
pub fn plan_about(
    builds: &[Build],
    now: &App,
    past: &[List],
    made_at: u64,
    about_release: &About,
    mut make: impl FnMut(&List, &str) -> Result<Made, String>,
) -> Result<Plan, Vec<String>> {
    if about_release.notes.len() > MAX_NOTES {
        return Err(vec![format!(
            "there are notes for {} languages, and the most is {MAX_NOTES}",
            about_release.notes.len()
        )]);
    }
    for (lang, note) in &about_release.notes {
        if lang.is_empty() || lang.len() > usize::from(u8::MAX) || lang.contains(char::is_control) {
            return Err(vec![format!("the language code `{lang}` isn't valid")]);
        }
        if note.is_empty() {
            return Err(vec![format!("the note for `{lang}` is empty")]);
        }
        if note.contains(char::is_control) {
            return Err(vec![format!(
                "the note for `{lang}` has a character that can't be seen"
            )]);
        }
        let chars = note.chars().count();
        if chars > MAX_NOTE_CHARS {
            return Err(vec![format!(
                "the note for `{lang}` has {chars} characters, and the most is {MAX_NOTE_CHARS}"
            )]);
        }
    }
    let inside = builds.iter().map(|build| &build.app.list);
    let old: Vec<&List> = inside.chain(past).collect();
    if let Some(other) = old.iter().find(|list| list.app != now.list.app) {
        return Err(vec![format!(
            "{} is another app than {}",
            other.app, now.list.app
        )]);
    }
    let last = old.iter().map(|list| list.number).max().unwrap_or(0);
    let number = last
        .checked_add(1)
        .ok_or(vec!["there is no higher number left".to_string()])?;
    let prev_important = old.iter().map(|list| list.important_at).max().unwrap_or(0);
    let prev_urgent = old.iter().map(|list| list.urgent_at).max().unwrap_or(0);
    let important_at = if about_release.weight >= Weight::Important {
        number
    } else {
        prev_important
    };
    let urgent_at = if about_release.weight == Weight::Urgent {
        number
    } else {
        prev_urgent
    };
    let mut finish = |can: &List, who: &str| {
        let made = make(can, who).map_err(|why| vec![why])?;
        let v2 = supports_v2(can);
        let about = List {
            app: now.list.app.clone(),
            number,
            made_for: can.short_name(),
            made_at,
            key: now.list.key.clone(),
            important_at: if v2 { important_at } else { 0 },
            urgent_at: if v2 { urgent_at } else { 0 },
            notes: if v2 {
                about_release.notes.clone()
            } else {
                BTreeMap::new()
            },
            ..List::default()
        };
        let release = Release::new(made, about)?;
        // Every one, not only the last: a phone can still hold what an old release saved.
        let mut changes = BTreeMap::new();
        for list in &old {
            for why in saved_changes(list, &release.list) {
                changes.insert(why, list.number);
            }
        }
        if changes.is_empty() {
            return Ok(release);
        }
        let changes = changes.into_iter();
        Err(changes
            .map(|(why, number)| {
                let is = |name: &String| {
                    why.strip_prefix(&**name)
                        .is_some_and(|it| it.starts_with(':'))
                };
                let list = old.iter().find(|list| list.number == number);
                let name = release.list.saved.keys().find(|name| is(name));
                let fix = match (list, name) {
                    (Some(list), Some(name)) => message::other_type(name, list, &release.list),
                    _ => String::new(),
                };
                format!("saved {why}, unlike in release {number}. {fix}")
            })
            .collect::<Vec<_>>())
    };

    // What a build runs now, if it's up to date.
    let runs = |build| -> &List {
        let build: &Build = build;
        let inside = &build.app.list;
        let short_name = inside.short_name();
        let sent = past.iter().filter(|past| past.made_for == short_name);
        let sent = sent.max_by_key(|list| list.number);
        sent.filter(|sent| sent.number > inside.number)
            .unwrap_or(inside)
    };
    let mut by_list: BTreeMap<String, Vec<&Build>> = BTreeMap::new();
    for build in builds {
        by_list
            .entry(build.app.list.short_name())
            .or_default()
            .push(build);
    }
    let mut groups = Vec::new();
    let mut new_hosts = BTreeSet::new();
    for (short_name, mut same) in by_list {
        same.sort_by_key(|build| build.number);
        let numbers = same.iter().map(|build| build.number);
        let release = finish(&same[0].app.list, &message::builds(numbers))?;
        let has: Vec<&List> = same.iter().map(|build| runs(build)).collect();
        let lacks = lacks(&same[0].app.list, &release.list);
        let way = if !lacks.is_empty() {
            Way::Store(lacks.iter().map(ToString::to_string).collect())
        } else if has.iter().all(|list| same_content(list, &release.list)) {
            Way::Nothing
        } else {
            for list in has {
                new_hosts.extend(release.list.hosts.difference(&list.hosts).cloned());
            }
            Way::Air(release.into())
        };
        groups.push(Group {
            builds: same.iter().map(|build| build.number).collect(),
            short_name,
            way,
        });
    }
    groups.sort_by(|a, b| a.builds.cmp(&b.builds));

    let newest = builds.iter().max_by_key(|build| build.number);
    let why = newest.map_or_else(
        || vec!["no build is in the store yet".to_string()],
        |newest| differences(&newest.app, now),
    );
    let mut store = None;
    if !why.is_empty() {
        let inside = finish(&now.list, "the new build")?;
        let lacks = lacks(&now.list, &inside.list);
        if !lacks.is_empty() {
            return Err(lacks
                .iter()
                .map(|lack| format!("in the new build {lack}"))
                .collect());
        }
        let before = newest.map(|build| &runs(build).hosts);
        let fresh = inside.list.hosts.iter();
        new_hosts.extend(
            fresh
                .filter(|h| !before.is_some_and(|b| b.contains(*h)))
                .cloned(),
        );
        store = Some(Store {
            build: newest.map_or(0, |build| build.number) + 1,
            why,
            inside,
        });
    }
    let version = match (&store, newest) {
        (Some(store), _) => format!("{}.0", store.build),
        (None, Some(newest)) => {
            let after = number - newest.app.list.number;
            format!("{}.{after}", newest.number)
        }
        (None, None) => unreachable!("without a build, the store needs one"),
    };
    Ok(Plan {
        number,
        version,
        weight: about_release.weight,
        notes: about_release.notes.clone(),
        groups,
        store,
        new_hosts,
    })
}

impl Release {
    /// `about` has everything that the compiler doesn't know.
    fn new(made: Made, about: List) -> Result<Self, Vec<String>> {
        let mut list = List {
            types: made.list.types,
            features: made.list.features,
            saved: made.list.saved,
            gone: made.list.gone,
            hosts: made.list.hosts,
            permissions: made.list.permissions,
            ..about
        };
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
        let encoded = list.encode();
        encoded.map_err(|why| vec![format!("the list of the release: {why}")])?;
        Ok(Release { list, modules })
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
    let mut last: BTreeMap<&String, u64> = BTreeMap::new();
    for list in old {
        for (name, _) in own(list) {
            let number = last.entry(name).or_default();
            *number = list.number.max(*number);
        }
    }
    let mut out = vec![];
    for names in names {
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
fn same_content(a: &List, b: &List) -> bool {
    a.files == b.files
        && a.hosts == b.hosts
        && a.saved == b.saved
        && a.gone == b.gone
        && a.key == b.key
}

/// Why `new` has to go to the store when `old` is there.
fn differences(old: &App, new: &App) -> Vec<String> {
    let half = |name: &str| match name {
        "engine" => "the engine".to_string(),
        name => format!("the native half of {name}"),
    };
    let mut out = Vec::new();
    for (name, contents) in &new.native {
        match old.native.get(name) {
            None => out.push(format!("{} is new", half(name))),
            Some(before) if before != contents => out.push(format!("{} changed", half(name))),
            Some(_) => {}
        }
    }
    if old.list.key != new.list.key {
        out.push("the first key is new".into());
    }
    let gone = old
        .native
        .keys()
        .filter(|name| !new.native.contains_key(*name));
    out.extend(gone.map(|name| format!("{} is gone", half(name))));
    out.extend(lacks(&old.list, &new.list).iter().map(|lack| match lack {
        Lack::Missing(feature) => format!("{feature} is new"),
        Lack::Changed(feature) => format!("{feature} looks different"),
        Lack::Permission(name) => format!("the permission {name} is new"),
    }));
    out.extend(
        lacks(&new.list, &old.list)
            .iter()
            .filter_map(|lack| match lack {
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
        self.sign_with(keys, &keys.first(), Signer::First, builds)
    }

    /// Signs the release that brings a new first key. `second` is the private half of the second key, wherever it's kept.
    /// Only builds that came with an older first key get it.
    pub fn sign_new_key(
        &self,
        keys: &Keys,
        second: &Path,
        builds: &[Build],
    ) -> Result<Vec<Signed>, String> {
        self.sign_with(keys, second, Signer::Second, builds)
    }

    fn sign_with(
        &self,
        keys: &Keys,
        private: &Path,
        by: Signer,
        builds: &[Build],
    ) -> Result<Vec<Signed>, String> {
        let second = keys.second_public()?;
        let verify: Box<Verify> = Box::new(sign::verify);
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
            let list = release.list.encode()?;
            let bytes = join(&sign::sign(private, &list)?, &list);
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
