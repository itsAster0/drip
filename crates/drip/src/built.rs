//! `drip built`: whether the finished app is the one that its list promises. A phone believes that list, so a wrong one would let a release
//! through that asks for something nobody there can do.

use crate::release::{Kept, Result, at, folder_of, list_inside, one, read, say};
use crate::targets;
use drip_engine::release::{List, file_path, sha256};
use drip_release::{Manifest, Plugin, mark, runs};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// `files` are the finished native code: each `libdrip.so`, and each `classes.dex`.
pub fn built(file: &str, manifest: &str, files: &[String]) -> bool {
    say(compare(&folder_of(file), Path::new(manifest), files))
}

fn compare(project: &Path, manifest_path: &Path, files: &[String]) -> Result<String> {
    let release = project.join("release");
    let kept = Kept::read(&release)?;
    let Some(build) = kept.builds.iter().max_by_key(|build| build.number) else {
        return Err(one(format!(
            "There is no app for the store in {} yet. `drip release` makes it",
            release.display()
        )));
    };
    let app = release.join("app");
    let list_path = app.join("release.list");
    let wrong = |path: &Path, why: &str| one(format!("{}: {why}", path.display()));
    let list = List::decode(&read(&list_path)?).map_err(|why| wrong(&list_path, why))?;
    let latest = list_inside(&build.app.list, runs(build, &kept.sent));
    if list != build.app.list && list != latest {
        let why = format!(
            "this isn't the list of build {}, the newest one",
            build.number
        );
        return Err(wrong(&app, &why));
    }

    let mut problems = vec![];
    for file in &list.files {
        let path = app.join(file_path(file.name));
        if sha256(&read(&path)?) != file.name {
            problems.extend(wrong(&path, "it's damaged"));
        }
    }
    let count = std::fs::read_dir(app.join("files")).map_err(|error| at(&app, error))?;
    let names: BTreeSet<_> = list.files.iter().map(|file| file.name).collect();
    if count.count() != names.len() {
        problems.extend(wrong(
            &app.join("files"),
            "there are files that its list doesn't name",
        ));
    }

    let manifest = Manifest::read(&read(manifest_path)?);
    let manifest = manifest.map_err(|why| wrong(manifest_path, &why))?;
    if manifest.app != list.app {
        let why = format!(
            "the app is {}, and its list is for {}",
            manifest.app, list.app
        );
        problems.extend(wrong(manifest_path, &why));
    }
    for permission in list.permissions.difference(&manifest.permissions) {
        let why = format!("the permission {permission} is in the app's list, and not here");
        problems.extend(wrong(manifest_path, &why));
    }
    for permission in manifest.permissions.difference(&list.permissions) {
        let why = format!("the permission {permission} is here, and not in the app's list");
        problems.extend(wrong(manifest_path, &why));
    }

    // `drip native` wrote this into the code. It names every native half, the engine, and what they can do.
    let mark = mark(&build.app);
    let mut seen = [false; 2];
    let mut others = vec![];
    for (at, end) in ["so", "dex"].into_iter().enumerate() {
        let all = files.iter().map(Path::new);
        for path in all.filter(|path| path.extension().is_some_and(|it| it == end)) {
            let bytes = read(path)?;
            if bytes.windows(mark.len()).any(|it| it == mark.as_bytes()) {
                seen[at] = true;
            } else {
                others.push((at, path));
            }
        }
    }
    // Each library is for another kind of phone. Of the classes, only one file has it.
    others.retain(|(at, _)| *at == 0 || !seen[1]);
    // The scripts inside use every plugin of the build, so a library for a processor on which one of them doesn't run has no place here.
    let plugins = native_plugins(project, &build.app.native)?;
    for path in files.iter().map(Path::new) {
        let abi = path.parent().and_then(Path::file_name);
        let target = abi.and_then(|abi| targets::of_folder(abi.to_str()?));
        let Some(target) = target.filter(|_| path.extension().is_some_and(|it| it == "so")) else {
            continue;
        };
        for (name, _) in plugins.iter().filter(|it| !it.1.runs_on(target)) {
            problems.extend(wrong(
                path,
                &format!(
                    "it's for `{}`, and the plugin `{name}` of build {} doesn't run there",
                    target, build.number
                ),
            ));
        }
    }
    for (_, path) in &others {
        problems.extend(wrong(
            path,
            &format!(
                "it has other native code than the list of build {} says",
                build.number
            ),
        ));
    }
    if !others.is_empty() {
        problems.push(
            "  Fix: run `drip native` and build the app again. When a native half or the engine has changed since, run `drip release` before"
                .into(),
        );
    } else if seen != [true; 2] {
        problems
            .push("Name each `libdrip.so` and each `classes.dex` that goes into the app".into());
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    Ok(format!(
        "Build {} can do what its list says: {} native files, {} permissions and release {}",
        build.number,
        files.len(),
        list.permissions.len(),
        list.number
    ))
}

/// Reads `plugin.drip` for each native plugin named by this build (excluding `engine`).
fn native_plugins(
    project: &Path,
    native: &BTreeMap<String, drip_engine::release::Name>,
) -> Result<BTreeMap<String, Plugin>> {
    let mut out = BTreeMap::new();
    for name in native.keys() {
        if name == "engine" {
            continue;
        }
        let native_dir = project.join("plugins").join(name).join("native");
        let (_, plugin) = crate::needs::read(&native_dir).map_err(one)?;
        out.insert(name.clone(), plugin);
    }
    Ok(out)
}
