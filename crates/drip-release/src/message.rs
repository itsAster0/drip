//! What `drip release` says.

use std::collections::BTreeSet;
use std::fmt;

use crate::{Group, Plan, Way};
use drip_engine::release::{List, Shape, Type, Weight};

impl fmt::Display for Plan {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let nothing = |group: &Group| group.way == Way::Nothing;
        if self.store.is_none() && self.groups.iter().all(nothing) {
            return writeln!(f, "Nothing has changed since the last release");
        }
        writeln!(f, "Release {}, version {}", self.number, self.version)?;
        if self.weight != Weight::Usual {
            let weight = match self.weight {
                Weight::Usual => "Usual",
                Weight::Important => "Important",
                Weight::Urgent => "Urgent",
            };
            writeln!(f, "Weight: {weight}")?;
        }
        for (lang, note) in &self.notes {
            writeln!(f, "Note ({lang}): {note}")?;
        }
        for group in &self.groups {
            let builds = builds(group.builds.iter().copied());
            match &group.way {
                Way::Air(release) => {
                    let bytes: usize = release.modules.values().map(Vec::len).sum();
                    let count = release.modules.len();
                    let files = if count == 1 { "file" } else { "files" };
                    writeln!(
                        f,
                        "Over the air to {builds}: {count} {files}, {bytes} bytes"
                    )?;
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
        if self.new_hosts.is_empty() {
            writeln!(f, "No new web addresses")
        } else {
            writeln!(f, "New web addresses that the app may ask:")?;
            lines(f, &self.new_hosts)
        }
    }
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
    let types: Vec<&Type> = match shape {
        Shape::Handle => vec![],
        Shape::New(of) => vec![of],
        Shape::Record(fields) => fields.iter().map(|field| &field.ty).collect(),
        Shape::Enum(cases) => cases.iter().flat_map(|case| &case.1).collect(),
    };
    let mut inside = vec![];
    for ty in types {
        shown_as(ty, &mut |name| {
            inside.push(name.to_string());
            String::new()
        });
    }
    shape == now && inside.iter().all(|name| is_same(name, old, new, seen))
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
fn base(name: &str) -> String {
    name.split_once('.').map_or(name, |it| it.1).into()
}

/// A type as the source has it.
fn shown(ty: &Type) -> String {
    shown_as(ty, &mut str::to_string)
}

/// The same, with what `name` makes of the name of each type of the app.
fn shown_as(ty: &Type, name: &mut dyn FnMut(&str) -> String) -> String {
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

fn lines<'a>(f: &mut fmt::Formatter, all: impl IntoIterator<Item = &'a String>) -> fmt::Result {
    all.into_iter().try_for_each(|one| writeln!(f, "  {one}"))
}
