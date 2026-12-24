//! What `drip release` says.

use std::fmt;

use crate::{Group, Plan, Way};
use drip_engine::release::Type;

impl fmt::Display for Plan {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let nothing = |group: &Group| group.way == Way::Nothing;
        if self.store.is_none() && self.groups.iter().all(nothing) {
            return writeln!(f, "Nothing has changed since the last release");
        }
        writeln!(f, "Release {}, version {}", self.number, self.version)?;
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

/// `same` are new ones of the same type, which may be the old one with another name.
pub fn lost<'a>(
    name: &str,
    number: u64,
    ty: &Type,
    same: impl Iterator<Item = &'a String>,
) -> String {
    let mut text = format!(
        "saved `{name}` is gone, so people lose what they have in it. In release {number} it was `{}`\n",
        shown(ty)
    );
    for new in same {
        text += &format!(
            "  `{new}` is new and has the same type. If it is the old one, give it the name, file and scope that it had\n"
        );
    }
    text + &format!(
        "  Fix: write it again. A plain `saved` with a new name can start with it, as `drip guide state` shows. Or if all of it may go, add this line to `release/gone`: {name}"
    )
}

/// `new` started with `name` in the release `since`.
pub fn moved(name: &str, new: &str, since: u64) -> String {
    let open = if new.contains(" in ") {
        ", with this scope open,"
    } else {
        ""
    };
    format!(
        "saved `{name}` is gone. `{new}` starts with it since release {since}, so who has opened that release or a later one{open} has the value there. Who comes from an older one loses it\n  Fix: write it again for as long as people may have a release before {since}. After that, add this line to `release/gone`: {name}"
    )
}

/// A type as the source has it.
fn shown(ty: &Type) -> String {
    let all = |of: &[Type]| of.iter().map(shown).collect::<Vec<_>>().join(", ");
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
        Type::Func(inputs, result) => format!("({}) -> {}", all(inputs), shown(result)),
        Type::Named(name) => name.clone(),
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
