//! `drip sync`: gets the releases that are on the server and not here, checks them, and gives the server what it has lost.

use crate::native::files_in;
use crate::release::{Kept, Result, at, folder_of, one, read, say, write};
use crate::send::{described, differences, settle, two_made_it};
use crate::server::Server;
use drip_engine::release::{File, List, Name, file_path, sha256};
use drip_release::{Manifest, Slip};
use drip_server::{Part, State};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

pub fn command(file: &str, manifest: &str) -> bool {
    say(sync(file, Path::new(manifest)))
}

fn sync(file: &str, manifest_path: &Path) -> Result<String> {
    let project = &folder_of(file);
    let manifest = Manifest::read(&read(manifest_path)?);
    let manifest = manifest.map_err(|why| one(format!("{}: {why}", manifest_path.display())))?;
    let server = Server::of(project, &manifest.app)?.ok_or_else(|| {
        one("No server is named\n  Fix: write `server https://..` with the address of your server into the file `release/settings`".into())
    })?;
    let release = project.join("release");
    let kept = Kept::read(&release)?;
    let book = server.book(kept.last_key())?.ok_or_else(|| {
        one(format!(
            "{} doesn't know {} yet\n  Fix: `drip release .. --send` brings it there",
            server.address, manifest.app
        ))
    })?;
    settle(project, Some(&book))?;
    let kept = Kept::read(&release)?;
    let state = &book.state;
    let (missing, other) = differences(&book, &kept);
    if let Some(slip) = other.first() {
        return Err(one(two_made_it(&server, slip)));
    }
    let mut out = String::new();
    for slip in &missing {
        println!("Gets {}", described(slip));
        bring(&server, &release, &kept, slip)?;
    }
    if !missing.is_empty() {
        out += "The lines for `drip bug` stay with whoever made a release, because the sources are in them. git has them\n";
    }
    let kept = Kept::read(&release)?;
    let modules = modules(&server, &release, &kept)?;
    if modules > 0 {
        let end = if modules == 1 { "" } else { "s" };
        out += &format!("Got {modules} more module{end}, for going back\n");
    }
    app(&release, &kept, state, &missing)?;
    out += &give_back(&server, &release, state)?;
    let sent: BTreeSet<u64> = kept.sent.iter().map(|it| it.number).collect();
    let only: Vec<String> = sent
        .iter()
        .filter(|it| !state.slips.contains_key(it))
        .map(u64::to_string)
        .collect();
    if !only.is_empty() {
        out += &format!(
            "Release {} is only here. `drip release .. --send` sends it\n",
            only.join(", ")
        );
    }
    if out.is_empty() {
        out += "Everything is here and there\n";
    }
    Ok(out)
}

/// Writes one release. Its lists come last, so when this stops in between, it's missing as before.
fn bring(server: &Server, release: &Path, kept: &Kept, slip: &Slip) -> Result<()> {
    let mut lists: BTreeMap<Name, List> = BTreeMap::new();
    for it in &slip.lists {
        let bytes = slip.list(it.list, |name| {
            server.get(Part::Paper(name)).map_err(|no| no.why)
        });
        let list = List::decode(&bytes.map_err(one)?);
        let list = list.map_err(|why| one(format!("The list {}: {why}", it.list)))?;
        lists.insert(it.list, list);
    }
    for file in lists.values().flat_map(|it| &it.files) {
        module(server, release, kept, file)?;
    }
    if let Some((number, list, native)) = slip.build {
        let builds = release.join("builds");
        let native = server.get(Part::Paper(native))?;
        whole(&builds.join(format!("{number}.native")), &native)?;
        let list = server.get(Part::Paper(list))?;
        whole(&builds.join(format!("{number}.list")), &list)?;
    }
    let sent = release.join("sent");
    let mut about = format!("version {}\n", slip.version);
    if let Some(back) = slip.back_to {
        about += &format!("back to {back}\n");
    }
    whole(
        &sent.join(format!("{}.about", slip.number)),
        about.as_bytes(),
    )?;
    for list in lists.values() {
        let bytes = list.encode().map_err(|why| one(why.into()))?;
        let name = format!("{}-{}.list", list.number, list.made_for);
        whole(&sent.join(name), &bytes)?;
    }
    Ok(())
}

/// Gets a module when it's missing here or damaged. Says whether it was.
fn module(server: &Server, release: &Path, kept: &Kept, file: &File) -> Result<bool> {
    if kept
        .module(file.name)
        .is_some_and(|it| sha256(&it) == file.name)
    {
        return Ok(false);
    }
    let bytes = server.get(Part::File(file.name))?;
    whole(&release.join("server").join(file_path(file.name)), &bytes)?;
    Ok(true)
}

/// Those of releases that are here already. git often leaves them out.
fn modules(server: &Server, release: &Path, kept: &Kept) -> Result<usize> {
    let files = kept.sent.iter().flat_map(|it| &it.files);
    let files: BTreeMap<Name, &File> = files.map(|it| (it.name, it)).collect();
    let mut count = 0;
    for file in files.into_values() {
        count += usize::from(module(server, release, kept, file)?);
    }
    Ok(count)
}

/// `release/app` is what the next build of the app takes with it. When somebody else made that build, it isn't here.
fn app(release: &Path, kept: &Kept, state: &State, missing: &[&Slip]) -> Result<()> {
    let newest = kept.builds.iter().max_by_key(|it| it.number);
    let slip = missing.iter().rev().find(|it| it.build.is_some());
    let (Some(build), Some(slip)) = (newest, slip) else {
        return Ok(());
    };
    if slip.build.map(|it| it.0) != Some(build.number) {
        return Ok(());
    }
    let new = release.join("waiting-app");
    if new.exists() {
        fs::remove_dir_all(&new).map_err(|error| at(&new, error))?;
    }
    let list = &build.app.list;
    for file in &list.files {
        let bytes = kept.module(file.name).filter(|it| sha256(it) == file.name);
        let bytes = bytes.ok_or_else(|| one(format!("The module {} isn't here", file.name)))?;
        write(&new.join(file_path(file.name)), &bytes)?;
    }
    write(
        &new.join("release.list"),
        &list.encode().map_err(|why| one(why.into()))?,
    )?;
    write(&new.join("second.der"), &state.second)?;
    write(&new.join("version"), slip.version.as_bytes())?;
    kept.replace_app(&new)
}

/// What the server has lost and somebody still has comes back to it. It refuses everything whose SHA-256 isn't right.
fn give_back(server: &Server, release: &Path, state: &State) -> Result<String> {
    let mut parts: BTreeSet<Part> = BTreeSet::new();
    let kept = Kept::read(release)?;
    for (_, slip) in state.slips.values() {
        parts.extend(slip.papers().into_iter().map(Part::Paper));
        let lists = kept.sent.iter().filter(|it| it.number == slip.number);
        parts.extend(lists.flat_map(|it| &it.files).map(|it| Part::File(it.name)));
    }
    let lacks = server.lacks(&parts)?;
    if lacks.is_empty() {
        return Ok(String::new());
    }
    let mut here: BTreeMap<Name, Vec<u8>> = BTreeMap::new();
    for path in files_in(release).map_err(one)? {
        let bytes = read(&path)?;
        here.insert(sha256(&bytes), bytes);
    }
    let (mut given, mut lost) = (0, 0);
    for part in lacks {
        let (Part::File(name) | Part::Paper(name)) = part;
        match here.get(&name) {
            Some(bytes) => {
                server.put(part, bytes)?;
                given += 1;
            }
            None => lost += 1,
        }
    }
    let mut out = String::new();
    if given > 0 {
        out += &format!(
            "{} had lost {given} files, and has them again\n",
            server.address
        );
    }
    if lost > 0 {
        out += &format!(
            "{} has lost {lost} files that aren't here either. `drip sync` on the computer that made the release may have them\n",
            server.address
        );
    }
    Ok(out)
}

/// Never half a file: a new one gets its name when all of it is written.
fn whole(path: &Path, bytes: &[u8]) -> Result<()> {
    let new = path.with_extension("new");
    write(&new, bytes)?;
    fs::rename(&new, path).map_err(|error| at(path, error))
}
