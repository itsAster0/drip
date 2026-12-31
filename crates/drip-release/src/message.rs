//! What `drip release` says.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use crate::{About, Back, BackTo, Group, Plan, Release, Way};
use drip_engine::release::{List, Shape, Type, Weight};

impl fmt::Display for Plan {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let nothing = |group: &Group| group.way == Way::Nothing;
        if self.store.is_none() && self.groups.iter().all(nothing) {
            writeln!(f, "Nothing has changed since the last release")?;
            if self.about.weight != Weight::Usual || !self.about.notes.is_empty() {
                writeln!(f, "So nothing goes out with this weight or note")?;
            }
            if self.newer_engine {
                writeln!(f, "A new app for the store would bring the newer engine")?;
            }
            return Ok(());
        }
        writeln!(f, "Release {}, version {}", self.number, self.version)?;
        write!(f, "{}", self.about)?;
        for group in &self.groups {
            let builds = builds(group.builds.iter().copied());
            match &group.way {
                Way::Air(release) => {
                    write!(f, "Over the air to {builds}: {}", size(release))?;
                    if let Some(part) = &group.part {
                        writeln!(
                            f,
                            ", with these files as they were in release {}",
                            part.from
                        )?;
                        lines(f, &part.files)?;
                    } else {
                        writeln!(f)?;
                    }
                }
                Way::Nothing => writeln!(f, "Nothing new for {builds}")?,
                Way::Store(why) => {
                    writeln!(f, "Only with an app from the store for {builds}:")?;
                    lines(f, why)?;
                }
            }
        }
        if let Some(store) = &self.store {
            writeln!(f, "The store needs build {}:", store.build)?;
            lines(f, &store.why)?;
        }
        put_back(f, self)?;
        if self.new_hosts.is_empty() {
            writeln!(f, "No new web addresses")?;
        } else {
            writeln!(f, "New web addresses that the app may ask:")?;
            lines(f, &self.new_hosts)?;
        }
        if self.newer_engine {
            writeln!(f, "A new app for the store would bring the newer engine")?;
        }
        Ok(())
    }
}

/// What people get back, and what they lose with it.
fn put_back(f: &mut fmt::Formatter, plan: &Plan) -> fmt::Result {
    let air = plan.groups.iter().filter_map(|group| match &group.way {
        Way::Air(release) => Some(&release.list),
        _ => None,
    });
    let lists: Vec<&List> = air
        .chain(plan.store.iter().map(|it| &it.inside.list))
        .collect();
    for (name, (from, to)) in &plan.about.restore {
        if !lists.iter().any(|it| it.restore.contains_key(name)) {
            writeln!(
                f,
                "`{name}` isn't put back, because this release doesn't save it"
            )?;
            continue;
        }
        let had = match from == to {
            true => format!("release {from}"),
            false => format!("releases {from} to {to}"),
        };
        writeln!(
            f,
            "Phones that had {had} get `{name}` back as it was before. What people changed in it since then is lost"
        )?;
    }
    Ok(())
}

impl fmt::Display for About {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        if self.weight != Weight::Usual {
            writeln!(f, "Weight: {:?}", self.weight)?;
        }
        let mut notes = self.notes.iter();
        notes.try_for_each(|(lang, note)| writeln!(f, "Note ({lang}): {note}"))
    }
}

/// `2 files, 812 bytes`, or `back to the app, no download` for a `to_app` release, plus any pictures on demand.
fn size(release: &Release) -> String {
    let pictures = release.list.air_assets.len();
    let picture_bytes: u64 = release
        .list
        .air_assets
        .values()
        .map(|it| (it.name, u64::from(it.size)))
        .collect::<BTreeMap<_, _>>()
        .into_values()
        .sum();
    let on_demand = if pictures == 0 {
        String::new()
    } else {
        let word = if pictures == 1 { "picture" } else { "pictures" };
        format!(", plus {pictures} {word} on demand, {picture_bytes} bytes")
    };
    if release.list.to_app {
        return if pictures == 0 {
            "back to the app, no download".into()
        } else {
            format!("back to the app{on_demand}")
        };
    }
    let bytes: usize = release.modules.values().map(Vec::len).sum();
    let count = release.modules.len();
    let files = if count == 1 { "file" } else { "files" };
    format!("{count} {files}, {bytes} bytes{on_demand}")
}

impl fmt::Display for Back {
    /// Without a word about which release it is, because the lists don't know their versions.
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}", self.plan.about)?;
        for group in &self.plan.groups {
            let builds = builds(group.builds.iter().copied());
            match &group.way {
                Way::Air(release) => {
                    writeln!(f, "Over the air to {builds}: {}", size(release))?;
                    let (now, then) = &self.changes[&group.short_name];
                    if let BackTo::Release(to) = self.to
                        && then.number < to
                    {
                        let ran = then.number;
                        writeln!(f, "  These had release {ran} when release {to} was new")?;
                    }
                    if let Some(group_targets) = self.targets.get(&group.short_name) {
                        let show_each = group_targets.len() > 1
                            || group_targets
                                .iter()
                                .any(|(_, _, extras)| !extras.is_empty());
                        if show_each {
                            for (build_num, base, extras) in group_targets {
                                if extras.is_empty() {
                                    writeln!(f, "  Build {build_num} goes back to release {base}")?;
                                } else {
                                    let list = release_list(extras);
                                    if group_targets.len() == 1 {
                                        writeln!(
                                            f,
                                            "  Build {build_num} goes back to release {base}"
                                        )?;
                                        writeln!(
                                            f,
                                            "  Apps made with `--inside` go back to {list}"
                                        )?;
                                    } else {
                                        writeln!(
                                            f,
                                            "  Build {build_num} goes back to release {base}; apps made with `--inside` go back to {list}"
                                        )?;
                                    }
                                }
                            }
                        }
                    }
                    let features =
                        |list: &List| list.features.keys().map(ToString::to_string).collect();
                    let hosts = |list: &List| {
                        list.hosts
                            .iter()
                            .map(|it| format!("the web address {it}"))
                            .collect()
                    };
                    differ(f, &features(now), &features(then))?;
                    differ(f, &hosts(now), &hosts(then))?;
                }
                Way::Nothing => writeln!(f, "Nothing changes for {builds}, which has this code")?,
                Way::Store(why) => {
                    writeln!(
                        f,
                        "Not for {builds}, which can't run it and keeps what it has:"
                    )?;
                    lines(f, why)?;
                }
            }
        }
        put_back(f, &self.plan)?;
        if self.changes.is_empty() {
            return Ok(());
        }
        if self.saved.is_empty() {
            return writeln!(f, "Nothing that people saved is lost or hidden");
        }
        writeln!(f, "What people have saved:")?;
        lines(f, &self.saved)
    }
}

/// What only one of two releases uses.
fn differ(f: &mut fmt::Formatter, now: &BTreeSet<String>, then: &BTreeSet<String>) -> fmt::Result {
    for it in then.difference(now) {
        writeln!(f, "  again with {it}")?;
    }
    for it in now.difference(then) {
        writeln!(f, "  without {it}")?;
    }
    Ok(())
}

/// The older release looks under the old name, and what is there stopped changing when the new one came.
pub fn back_to_name(name: &str, new: Option<&str>, since: u64) -> String {
    let (is, stays) = match new {
        Some(new) => (
            format!("is `{new}`"),
            format!("What is in `{new}` stays on the phone"),
        ),
        None => (
            "has another name".into(),
            "What is under that one stays on the phone".into(),
        ),
    };
    format!(
        "`{name}` {is} since release {since}. People see what they had before that, or its first value. {stays}, and a later release finds it"
    )
}

pub fn back_to_gone(name: &str, since: u64) -> String {
    format!(
        "`{name}` could go since release {since}, because it's in `release/gone`. Where a phone has removed it, it begins with its first value"
    )
}

pub fn back_without(name: &str, fields: &BTreeSet<String>, by: u64) -> String {
    format!(
        "`{name}` begins with its first value where release {by} saved it, because that is without {}. What is there stays on the phone until the app sets `{name}`, and is lost then",
        all_of(fields)
    )
}

pub fn back_with(name: &str, fields: &BTreeSet<String>, by: u64) -> String {
    format!(
        "`{name}` has {} since release {by}. That is lost once the app changes the value",
        all_of(fields)
    )
}

pub fn back_open(name: &str, by: u64) -> String {
    format!(
        "`{name}` is private since release {by}. What the app saves there from now on can be read in its files"
    )
}

pub fn back_stays(name: &str, by: u64) -> String {
    format!("`{name}` came with release {by}. It stays on the phone, and a later release finds it")
}

pub fn unread(why: &str, by: u64, code: u64) -> String {
    format!(
        "saved {why} between release {code} and release {by}, so the old code can't read what people have\n  Fix: repair it in a new release, with `drip release`"
    )
}

fn all_of(fields: &BTreeSet<String>) -> String {
    let all: Vec<String> = fields.iter().map(|it| format!("`{it}`")).collect();
    all.join(", ")
}

/// `same` are new ones of the same type, which may be the old one with another name. `others` says whether there is any new one.
pub fn lost<'a>(
    name: &str,
    ty: &Type,
    old: &List,
    now: &List,
    same: impl Iterator<Item = &'a String>,
    others: bool,
) -> String {
    let mut text = format!(
        "saved `{name}` is gone, so people lose what they have in it. In release {} it was `{}`\n",
        old.number,
        shown(ty)
    );
    let mut same = same.peekable();
    if others && same.peek().is_none() {
        let (was, next) = was_with(name, ty, old, now);
        text += &format!(
            "  If a new one with another type takes its place, write `{was}` at the end of its line{next}\n"
        );
    }
    for new in same {
        let fix = match was(name, new) {
            Some(fix) => format!("If it is the old one, {fix}"),
            None => {
                "If it is the old one, give it the name, file and scope that it had".to_string()
            }
        };
        text += &format!("  `{new}` is new and has the same type. {fix}\n");
    }
    text + &format!(
        "  Fix: {}{}{name}\n",
        "write it again. Or if all of it may go, ", "add this line to `release/gone`: "
    )
}

/// How this value gets the type that it has in `new`. In `old` it has another one.
pub fn other_type(name: &str, old: &List, new: &List) -> String {
    let ty = old.saved.get(name).unwrap_or(&Type::Nil);
    let (was, next) = was_with(name, ty, old, new);
    if new.gone.contains(name) {
        format!(
            "Say after its old name what it was, and what makes the new value from it: `{was}`{next}"
        )
    } else {
        format!("Give the new value a new name, and make it from the old one: `{was}`{next}")
    }
}

/// `was me: OldProfile? => ..`, and what to say after it about the types that need a name of their own.
fn was_with(name: &str, ty: &Type, old: &List, new: &List) -> (String, String) {
    let own = name.split(" in ").next().unwrap_or(name);
    let mut gone: Vec<String> = vec![];
    let ty = shown_as(ty, &mut |ty| {
        let base = base(ty);
        if is_same(ty, old, new, &mut BTreeSet::new()) {
            return base;
        }
        let shown = format!("Old{base}");
        if !gone.contains(&base) {
            gone.push(base);
        }
        shown
    });
    let next = gone.iter().map(|base| {
        format!(". `Old{base}` is the type `{base}` as it was, which you write next to the new one")
    });
    (format!("was {}: {ty} => ..", base(own)), next.collect())
}

/// Whether two values with the same type also have the same in all types of the app that it names.
pub fn is_same_type(ty: &Type, old: &List, new: &List) -> bool {
    let mut same = true;
    shown_as(ty, &mut |name| {
        same &= is_same(name, old, new, &mut BTreeSet::new());
        String::new()
    });
    same
}

/// Whether a type of the app is the same in both, with all that is in it.
fn is_same(name: &str, old: &List, new: &List, seen: &mut BTreeSet<String>) -> bool {
    if !seen.insert(name.to_string()) {
        return true;
    }
    let (Some(shape), Some(now)) = (old.types.get(name), new.types.get(name)) else {
        return false;
    };
    let mut inside = vec![];
    for ty in types_in(shape) {
        shown_as(ty, &mut |name| {
            inside.push(name.to_string());
            String::new()
        });
    }
    shape == now && inside.iter().all(|name| is_same(name, old, new, seen))
}

/// The types that stand in a type of the app.
pub fn types_in(shape: &Shape) -> Vec<&Type> {
    match shape {
        Shape::Handle => vec![],
        Shape::New(of) => vec![of],
        Shape::Record(fields) => fields.iter().map(|field| &field.ty).collect(),
        Shape::Enum(cases) => cases.iter().flat_map(|case| &case.1).collect(),
    }
}

/// How the source says that a value has another name now. Nothing when that isn't enough, as for one that was in another kind of scope.
fn was(old: &str, new: &str) -> Option<String> {
    let parts = |name: &str| -> Vec<(String, String)> {
        let parts = name.split(" in ");
        let parts = parts.map(|part| part.split_once('(').unwrap_or((part, "")));
        parts.map(|(a, b)| (a.into(), b.into())).collect()
    };
    let (old, new) = (parts(old), parts(new));
    if old.len() != new.len() {
        return None;
    }
    let mut other = old.iter().zip(&new).filter(|(old, new)| old != new);
    let ((old_name, old_keys), (new_name, new_keys)) = other.next()?;
    // The inputs of a source are a scope with its name, which goes along.
    let is_source = *old_name == old[0].0 && *new_name == new[0].0;
    let rest =
        other.filter(|(a, b)| !(is_source && a.0 == *old_name && b.0 == *new_name && a.1 == b.1));
    if old_keys != new_keys || rest.count() > 0 {
        return None;
    }
    let file = |name: &str| name.split('.').next().map(str::to_string);
    // What a screen or a view keeps has a scope of its own around it, and there its own name is enough.
    let is_in_view = new.get(1).is_some_and(|scope| scope.0.ends_with(" saved"));
    let shown = if is_source && is_in_view {
        old_name.rsplit('.').next().unwrap_or(old_name)
    } else if file(old_name) == file(new_name) {
        old_name.split_once('.').map_or(&**old_name, |it| it.1)
    } else {
        old_name
    };
    Some(if is_source {
        format!("write `was {shown}` at the end of its line")
    } else {
        format!("write `was {shown}` before the `{{` of `{new_name}`")
    })
}

/// `first` stands before `second` among the names from before.
pub fn swapped(name: &str, first: &str, second: &str) -> String {
    format!(
        "saved `{name}` was `{second}` after it was `{first}`, so a phone that has both would take the older value\n  Fix: write the last name first in the `was`"
    )
}

/// `new` started with `name` in the release `since`, or has it as a name from before since then.
pub fn moved(name: &str, new: &str, since: u64) -> String {
    let open = if new.contains(" in ") {
        ", with this scope open,"
    } else {
        ""
    };
    format!(
        "saved `{name}` is gone. `{new}` has its value since release {since}, so who has opened that release or a later one{open} has the value there. Who comes from an older one loses it\n  Fix: write it again, or name it in a `was`, for as long as people may have a release before {since}. After that, add this line to `release/gone`: {name}"
    )
}

/// The same while the `was` is still there.
pub fn stays(name: &str, new: &str, since: u64) -> String {
    format!(
        "saved `{new}` was `{name}` before release {since}. Its `was` has to stay for as long as people may have a release before {since}. \
         After that, take it out and add this line to `release/gone`: {name}\n"
    )
}

/// The name of a type in its own file.
pub fn base(name: &str) -> String {
    name.split_once('.').map_or(name, |it| it.1).into()
}

/// A type as the source has it.
fn shown(ty: &Type) -> String {
    shown_as(ty, &mut str::to_string)
}

/// The same, with what `name` makes of the name of each type of the app.
pub fn shown_as(ty: &Type, name: &mut dyn FnMut(&str) -> String) -> String {
    let mut shown = |ty: &Type| shown_as(ty, name);
    match ty {
        Type::Nil => "nil".into(),
        Type::Int => "int".into(),
        Type::Num => "num".into(),
        Type::Bool => "bool".into(),
        Type::Text => "text".into(),
        Type::Duration => "duration".into(),
        Type::Time => "time".into(),
        Type::Date => "date".into(),
        Type::List(of) => format!("[{}]", shown(of)),
        Type::Opt(of) => format!("{}?", shown(of)),
        Type::Private(of) => format!("private {}", shown(of)),
        Type::Map(key, of) => format!("[{}: {}]", shown(key), shown(of)),
        Type::Fail(of, _) => format!("{}!", shown(of)),
        Type::Func(inputs, result) => {
            let inputs: Vec<String> = inputs.iter().map(&mut shown).collect();
            format!("({}) -> {}", inputs.join(", "), shown(result))
        }
        Type::Named(of) if of.contains('.') => name(of),
        Type::Named(of) => of.clone(),
    }
}

/// `build 41` or `builds 40, 41`
pub fn builds(numbers: impl Iterator<Item = u32>) -> String {
    let all: Vec<String> = numbers.map(|number| number.to_string()).collect();
    let word = if all.len() == 1 { "build" } else { "builds" };
    format!("{word} {}", all.join(", "))
}

/// `release 5` or `releases 3, 5`
fn release_list(numbers: &[u64]) -> String {
    let all: Vec<String> = numbers.iter().map(u64::to_string).collect();
    let word = if all.len() == 1 {
        "release"
    } else {
        "releases"
    };
    format!("{word} {}", all.join(", "))
}

fn lines<'a>(f: &mut fmt::Formatter, all: impl IntoIterator<Item = &'a String>) -> fmt::Result {
    all.into_iter().try_for_each(|one| writeln!(f, "  {one}"))
}
