//! The plain web folder has the same patches as a server. Sync can make them
//! from the checked modules too, without sending or signing anything extra.

use crate::release::Kept;
use drip_engine::release::List;
use drip_server::{Folder, patches::Bases};
use std::path::Path;

pub(crate) fn write<'a>(
    folder: &Path,
    kept: &Kept,
    targets: impl Iterator<Item = (&'a List, Option<&'a str>)>,
) {
    let mut old: Vec<_> = kept.sent.iter().collect();
    old.sort_by_key(|it| std::cmp::Reverse(it.number));
    let mut store = None;
    for (list, preview) in targets {
        let [target] = list.files.as_slice() else {
            continue;
        };
        let mut bases = Bases::default();
        for build in &kept.builds {
            let inside = &build.app.list;
            if inside.made_for == list.made_for
                && inside.number < list.number
                && let [file] = inside.files.as_slice()
            {
                bases.add(file.name, true, false);
            }
        }
        for before in &old {
            if before.number >= list.number || before.made_for != list.made_for {
                continue;
            }
            let [file] = before.files.as_slice() else {
                continue;
            };
            if file.name == target.name {
                continue;
            }
            let other = kept.history.preview_of(before.number);
            if preview.is_some() && other.is_some() && preview != other {
                continue;
            }
            let inside = kept.builds.iter().any(|it| {
                it.app.list.made_for == before.made_for
                    && (it.app.list.number == before.number || it.insides.contains(&before.number))
            });
            bases.add(file.name, inside, preview == other);
        }
        let Some(store) = store.get_or_insert_with(|| Folder::new(&folder.join("server")).ok())
        else {
            return;
        };
        bases.write(store, target.name, |name| kept.module(name), None);
    }
    // Somebody copies this folder to a web server. It only goes when it's empty.
    let _ = std::fs::remove_dir(folder.join("server/tmp"));
}
