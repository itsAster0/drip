//! Going back to an older release: a new one with a new number and the old code. `docs/release.md` has the rules, in "Going back".

use std::collections::{BTreeMap, BTreeSet};

use drip_engine::release::{
    Field, File, Key, Kind, Lack, List, Name, Shape, Type, lacks, saved_changes, sha256,
};

use crate::{
    About, Build, Group, OLDER_FORMAT, Plan, Release, Way, alike, code_of, is_about, message, next,
    own, runs, version_with,
};

/// What is kept about each release next to its lists, because they don't say it.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Sent {
    /// For people, such as `42.3`.
    pub version: String,
    /// The release whose code it has again, after going back. That one never went back itself.
    pub back_to: Option<u64>,
}

/// Every release so far, by its number, and which of them count when somebody goes back.
#[derive(Clone, Debug, Default)]
pub struct History {
    all: BTreeMap<u64, Sent>,
    /// Those that weren't undone, the newest last. One that went back stands where the release was whose code it has.
    good: Vec<u64>,
}

impl History {
    pub fn new(all: BTreeMap<u64, Sent>) -> Self {
        let mut history = History { all, good: vec![] };
        for (&number, sent) in &history.all {
            let same = |&good: &u64| Some(history.code_of(good)) == sent.back_to;
            if let Some(at) = history.good.iter().position(same) {
                history.good.truncate(at);
            }
            history.good.push(number);
        }
        history
    }

    /// The release that this one has its code from. Nearly always that is itself.
    pub fn code_of(&self, number: u64) -> u64 {
        let sent = self.all.get(&number);
        sent.and_then(|it| it.back_to).unwrap_or(number)
    }

    pub fn went_back(&self, number: u64) -> bool {
        self.code_of(number) != number
    }

    /// The newest one.
    pub fn last(&self) -> Option<u64> {
        self.good.last().copied()
    }

    pub fn version(&self, number: u64) -> &str {
        self.all.get(&number).map_or("", |it| &it.version)
    }

    /// The highest app build number noted in any release, including those that went back.
    pub fn highest_build(&self) -> u32 {
        self.highest_build_info().map_or(0, |(build, _, _)| build)
    }

    /// For the highest build number noted in `self.all`: `(build, base_release, max_patch)`.
    pub(crate) fn highest_build_info(&self) -> Option<(u32, u64, u64)> {
        let mut best: Option<(u32, u64, u64)> = None;
        for (&number, sent) in &self.all {
            let Some((build, patch)) = parse_version(&sent.version) else {
                continue;
            };
            let base = number.saturating_sub(patch);
            match best {
                Some((b, _, _)) if build < b => {}
                Some((b, old_base, old_patch)) if build == b => {
                    best = Some((b, old_base.min(base), old_patch.max(patch)));
                }
                _ => best = Some((build, base, patch)),
            }
        }
        best
    }

    /// `@` is the newest, `@-1` the good one before it, and `42.7` the one with this version.
    pub fn find(&self, name: &str) -> Result<u64, String> {
        if self.all.is_empty() {
            return Err("Nothing was released here yet".into());
        }
        let Some((channel, back)) = name.split_once('@') else {
            let mut all = self.all.iter();
            let found = all.find(|(_, sent)| sent.version == name);
            return found.map(|it| *it.0).ok_or_else(|| {
                format!(
                    "There is no release `{name}`. {}",
                    self.names(self.all.keys())
                )
            });
        };
        if !channel.is_empty() {
            return Err(format!(
                "There are no channels yet, so `{name}` is nothing. `@{back}` is without one"
            ));
        }
        let back = match back.strip_prefix('-') {
            None if back.is_empty() => Some(0),
            // `parse` would also take `+1`.
            Some(count) if count.bytes().all(|it| it.is_ascii_digit()) => count.parse().ok(),
            _ => None,
        };
        let back: usize = back.ok_or_else(|| {
            format!("`{name}` is no release. `@` is the newest, `@-1` the good one before it, and `42.7` the one with this version")
        })?;
        let mut good = self.good.iter().rev();
        good.nth(back).copied().ok_or_else(|| {
            format!(
                "`{name}` is before the first release. {}",
                self.names(self.good.iter())
            )
        })
    }

    /// The newest ten, with what `@` calls them.
    fn names<'a>(&self, all: impl DoubleEndedIterator<Item = &'a u64>) -> String {
        let all = all.rev().take(10).map(|number| {
            let version = self.version(*number);
            let good = self.good.iter().rev().position(|it| it == number);
            match good {
                Some(0) => format!("{version} (`@`)"),
                Some(back) => format!("{version} (`@-{back}`)"),
                None => format!("{version} (undone)"),
            }
        });
        let all: Vec<String> = all.collect();
        format!("The newest are {}", all.join(", "))
    }
}

/// What going back would do.
#[derive(Clone, PartialEq, Debug)]
pub struct Back {
    /// The release whose code it is.
    pub to: u64,
    /// As that of any release, and signed like it.
    pub plan: Plan,
    /// For each build that gets it, by its short name: the list that it has now, and the older one whose code comes back.
    pub changes: BTreeMap<String, (List, List)>,
    /// What people have saved and don't see any more, or lose. A line for each.
    pub saved: Vec<String>,
}

/// What the developer's folder knows of the releases so far.
pub struct Before<'a> {
    /// The lists of every release ever sent.
    pub past: &'a [List],
    pub history: &'a History,
    /// The names that a value got later, each with its first release.
    pub moved: &'a BTreeMap<String, BTreeMap<String, u64>>,
}

/// Plans the release that brings back the code of release `to`. `file` gives a module by its name. An error stops everything.
pub fn back(
    builds: &[Build],
    key: &Key,
    before: &Before,
    to: u64,
    made_at: u64,
    about: &About,
    mut file: impl FnMut(Name) -> Result<Vec<u8>, String>,
) -> Result<Back, Vec<String>> {
    let Before {
        past,
        history,
        moved,
    } = *before;
    let to = history.code_of(to);
    let newest = builds.iter().max_by_key(|build| build.number);
    let newest = newest.ok_or(vec!["No app build is in use".to_string()])?;
    let inside = builds.iter().map(|build| &build.app.list);
    let old: Vec<&List> = inside.chain(past).collect();
    let next = next(&newest.app.list.app, key, &old, made_at, about)?;
    // What phones may have saved since. One that went back wrote nothing that isn't in an older one.
    let later = |list: &List| {
        let mut later: Vec<&List> = old
            .iter()
            .copied()
            .filter(|it| it.number > list.number && !history.went_back(it.number))
            .collect();
        later.sort_by_key(|it| it.number);
        later
    };
    let mut groups = vec![];
    let mut changes = BTreeMap::new();
    let mut new_hosts = BTreeSet::new();
    let (mut saved, mut stops) = (BTreeMap::new(), BTreeSet::new());
    let newest_code = code_of(&newest.app.list);
    for (short_name, same) in alike(builds) {
        let can = &same[0].app.list;
        let of = |way| Group {
            builds: same.iter().map(|build| build.number).collect(),
            short_name: short_name.clone(),
            way,
        };
        let code = code_for(can, &short_name, past, history, to)
            .ok_or_else(|| vec![format!("release/sent has no list of release {to}")])?;
        let missing = lacks(can, code);
        if !missing.is_empty() {
            let why = if missing
                .iter()
                .any(|lack| matches!(lack, Lack::Missing(f) if f.kind == Kind::Code))
            {
                vec![OLDER_FORMAT.into()]
            } else {
                missing.iter().map(ToString::to_string).collect()
            };
            groups.push(of(Way::Store(why)));
            continue;
        }
        let has: Vec<&List> = same.iter().map(|build| runs(build, past)).collect();
        if has.iter().all(|it| {
            it.files == code.files
                && it.exports == code.exports
                && it.hosts == code.hosts
                && it.key == *key
        }) {
            groups.push(of(Way::Nothing));
            continue;
        }
        if newest_code.is_some() && code_of(can) != newest_code {
            groups.push(of(Way::Store(vec![OLDER_FORMAT.into()])));
            continue;
        }
        let later = later(code);
        let mut list = List {
            made_for: short_name.clone(),
            exports: code.exports.clone(),
            types: code.types.clone(),
            features: code.features.clone(),
            saved: code.saved.clone(),
            gone: code.gone.clone(),
            hosts: code.hosts.clone(),
            permissions: code.permissions.clone(),
            files: code.files.clone(),
            ..next.clone()
        };
        // What was gone then can have come back since, and has to stay for the release after this one.
        for (name, _) in later.iter().flat_map(|it| own(it)) {
            list.gone.remove(name);
        }
        stops.extend(unread(code, &later));
        saved.extend(told(code, &later, moved));
        // A phone takes no release with a value that it can't read, whatever happens to that. So one that begins anew, as the developer
        // has just read, isn't in the list. The code finds what is there by itself, and leaves alone what it can't read.
        for old in &old {
            for why in saved_changes(old, &list) {
                list.saved.retain(|name, _| !is_about(&why, name));
            }
        }
        let mut modules = BTreeMap::new();
        for it in &list.files {
            modules.insert(it.name, whole(it, file(it.name)).map_err(|why| vec![why])?);
        }
        let encoded = list.encode();
        encoded.map_err(|why| vec![format!("the list of the release: {why}")])?;
        for it in &has {
            new_hosts.extend(list.hosts.difference(&it.hosts).cloned());
        }
        // The list inside an app build has all that the build can do. What the scripts in it use is only in the one that was kept.
        let now = has.iter().max_by_key(|it| it.number).expect("a build");
        let used = |it: &&List| it.number == now.number && it.made_for == short_name;
        let now = past.iter().find(used).unwrap_or(now);
        changes.insert(short_name.clone(), (now.clone(), code.clone()));
        groups.push(of(Way::Air(Release { list, modules }.into())));
    }
    if !stops.is_empty() {
        return Err(stops.into_iter().collect());
    }
    groups.sort_by(|a, b| a.builds.cmp(&b.builds));
    let number = next.number;
    Ok(Back {
        to,
        plan: Plan {
            number,
            version: version_with(newest, history, number),
            about: about.clone(),
            groups,
            store: None,
            newer_engine: false,
            new_hosts,
        },
        changes,
        saved: saved.into_values().collect(),
    })
}

/// What builds like this one ran when release `to` was the newest. Those that came later get what was made for others then, when they can
/// run it.
fn code_for<'a>(
    can: &List,
    short_name: &str,
    past: &'a [List],
    history: &History,
    to: u64,
) -> Option<&'a List> {
    let own = past
        .iter()
        .filter(|it| it.made_for == short_name && it.number <= to);
    if let Some(own) = own.max_by_key(|it| it.number) {
        // Its list leaves out what couldn't be read then.
        let code = history.code_of(own.number);
        return if code == own.number {
            Some(own)
        } else {
            code_for(can, short_name, past, history, code)
        };
    }
    let mut made = past.iter().filter(|it| it.number == to);
    let fits = made.clone().find(|it| lacks(can, it).is_empty());
    fits.or_else(|| made.next())
}

pub(crate) fn whole(file: &File, bytes: Result<Vec<u8>, String>) -> Result<Vec<u8>, String> {
    let bytes = bytes?;
    if bytes.len() != file.size as usize || sha256(&bytes) != file.name {
        return Err(format!(
            "The file {} is damaged: its SHA-256 is another one than its name",
            file.name
        ));
    }
    Ok(bytes)
}

/// A line for each value of `code` that one of the later releases saved in a way that `code` can't make anything of. `drip release` lets
/// no such change through, so this is for lists that something else made.
fn unread(code: &List, later: &[&List]) -> Vec<String> {
    // A field that isn't there, or had no default, stops nobody here: `told` says what happens to it.
    let mut lenient = code.clone();
    for shape in lenient.types.values_mut() {
        if let Shape::Record(fields) = shape {
            fields.iter_mut().for_each(|field| field.default = true);
        }
    }
    let mut out = vec![];
    for list in later {
        for why in saved_changes(list, &lenient) {
            // Under a name from before, a release reads and doesn't write.
            if own(list).any(|(name, _)| is_about(&why, name)) {
                out.push(message::unread(&why, list.number, code.number));
            }
        }
    }
    out
}

/// What happens to saved values when `code` comes after `later`, by their names and what it's about.
fn told(
    code: &List,
    later: &[&List],
    moved: &BTreeMap<String, BTreeMap<String, u64>>,
) -> BTreeMap<(String, u8), String> {
    let mut out = BTreeMap::new();
    let mut new_names = BTreeSet::new();
    for (name, ty) in own(code) {
        // The first release that did it says since when.
        let mut say = |what: u8, line: String| {
            out.entry((name.clone(), what)).or_insert(line);
        };
        if let Some(list) = later.iter().find(|it| it.gone.contains(name)) {
            let new = moved.get(name).into_iter().flatten();
            let new = new.filter(|(new, _)| later.iter().any(|it| own(it).any(|it| it.0 == *new)));
            let new = new.min_by_key(|it| it.1).map(|it| it.0);
            new_names.extend(new);
            let renamed = new.is_some() || list.saved.contains_key(name);
            let line = if renamed {
                message::back_to_name(name, new.map(|it| &**it), list.number)
            } else {
                message::back_to_gone(name, list.number)
            };
            say(0, line);
        }
        for list in later {
            let Some((_, saved)) = own(list).find(|it| it.0 == name) else {
                continue;
            };
            let fields = Fields::compare((saved, list), (ty, code));
            if !fields.missing.is_empty() {
                say(1, message::back_without(name, &fields.missing, list.number));
            } else if !fields.extra.is_empty() {
                say(2, message::back_with(name, &fields.extra, list.number));
            }
            if fields.private {
                say(3, message::back_open(name, list.number));
            }
        }
    }
    let known: BTreeSet<&String> = code.saved.keys().collect();
    for list in later {
        for (name, _) in own(list).filter(|it| !known.contains(it.0)) {
            if !new_names.contains(name) {
                let line = message::back_stays(name, list.number);
                out.entry((name.clone(), 4)).or_insert(line);
            }
        }
    }
    out
}

/// How the types of a value differ between the release that saved it and the older one that reads it again.
#[derive(Default)]
struct Fields {
    /// Those that the older one needs, because they have no default.
    missing: BTreeSet<String>,
    /// Those that only the newer one knows.
    extra: BTreeSet<String>,
    /// Only the newer one hides the value.
    private: bool,
}

impl Fields {
    fn compare(saved: (&Type, &List), read: (&Type, &List)) -> Self {
        let mut out = Fields::default();
        let (from, hidden) = reached(saved.0, saved.1);
        let (to, hides) = reached(read.0, read.1);
        out.private = hidden && !hides;
        for name in from.intersection(&to) {
            let shapes = (saved.1.types.get(name), read.1.types.get(name));
            let (Some(Shape::Record(from)), Some(Shape::Record(to))) = shapes else {
                continue;
            };
            let shown = |field: &str| format!("{}.{field}", message::base(name));
            let lacks = |all: &[Field], name: &str| all.iter().all(|it| it.name != name);
            let missing = to.iter().filter(|it| !it.default && lacks(from, &it.name));
            out.missing.extend(missing.map(|it| shown(&it.name)));
            let extra = from.iter().filter(|it| lacks(to, &it.name));
            out.extra.extend(extra.map(|it| shown(&it.name)));
        }
        out
    }
}

/// The types of the app in this one, however deep, and whether anything in it is private.
fn reached(ty: &Type, list: &List) -> (BTreeSet<String>, bool) {
    let mut found = BTreeSet::new();
    let mut private = false;
    let mut left = vec![ty];
    while let Some(ty) = left.pop() {
        let mut names = vec![];
        let shown = message::shown_as(ty, &mut |name| {
            names.push(name.to_string());
            String::new()
        });
        private |= shown.contains("private ");
        for name in names {
            let shape = list.types.get(&name);
            if found.insert(name) {
                left.extend(shape.into_iter().flat_map(message::types_in));
            }
        }
    }
    (found, private)
}

fn parse_version(version: &str) -> Option<(u32, u64)> {
    let (build, patch) = version.split_once('.')?;
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if !digits(build) || !digits(patch) {
        return None;
    }
    Some((build.parse().ok()?, patch.parse().ok()?))
}
