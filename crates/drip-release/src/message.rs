//! What `drip release` says.

use std::fmt;

use crate::{Group, Plan, Way};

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

/// `build 41` or `builds 40, 41`
pub fn builds(numbers: impl Iterator<Item = u32>) -> String {
    let all: Vec<String> = numbers.map(|number| number.to_string()).collect();
    let word = if all.len() == 1 { "build" } else { "builds" };
    format!("{word} {}", all.join(", "))
}

fn lines<'a>(f: &mut fmt::Formatter, all: impl IntoIterator<Item = &'a String>) -> fmt::Result {
    all.into_iter().try_for_each(|one| writeln!(f, "  {one}"))
}
