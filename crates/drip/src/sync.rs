//! `drip sync`: gets the releases that are on the server and not here, checks them, and gives the server what it has lost.

use crate::cli;
use crate::json::{list, object, text};
use crate::native::files_in;
use crate::paint;
use crate::release::{Kept, Result, at, back_in, folder_of, one, read, say, write};
use crate::send::{described, differences, settle, two_made_it};
use crate::server::Server;
use drip_engine::release::{List, Name, file_path, packed_file_path, sha256};
use drip_release::{Keys, Manifest, SignerConfig, Slip, Went, unsigned};
use drip_server::{Part, State};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

pub fn command(it: cli::Sync) -> bool {
    paint::json_mode(it.json);
    let result = sync(
        &it.app.app.file,
        Path::new(&it.app.manifest),
        it.restore,
        it.sign.sign_cmd,
    );
    if it.json {
        return match result {
            Ok((said, json)) => {
                say(Ok(said));
                println!("{json}");
                true
            }
            Err(errors) => {
                let messages = errors.clone();
                say(Err(errors));
                println!("{}", crate::json::failed(&messages));
                false
            }
        };
    }
    say(result.map(|it| it.0))
}

fn sync(
    file: &str,
    manifest_path: &Path,
    restore: bool,
    sign_cmd: Option<String>,
) -> Result<(String, String)> {
    let project = &folder_of(file);
    let manifest = Manifest::read(&read(manifest_path)?);
    let manifest = manifest.map_err(|why| one(format!("{}: {why}", manifest_path.display())))?;
    let signer = SignerConfig::from_cli(sign_cmd, None).map_err(one)?;
    let keys = Keys::new(project).with_signer(signer);
    let release = project.join("release");
    let kept = Kept::read(&release)?;
    let server = Server::of(project, &manifest.app)?
        .ok_or_else(|| {
            one("No server is named\n  Fix: write `server https://..` with the address of your server into the file `release/settings`".into())
        })?
        .with_keys(keys)
        .with_known_first(kept.last_key().map(|it| it.public.clone()));
    let book = server.book(kept.last_key())?.ok_or_else(|| {
        one(format!(
            "{} doesn't know {} yet\n  Fix: `drip release .. --send` brings it there",
            server.address, manifest.app
        ))
    })?;
    settle(project, Some(&book))?;
    let kept = Kept::read(&release)?;
    let state = &book.state;
    let live_papers = state.live_papers();
    let (missing, other) = differences(&book, &kept);
    if let Some(slip) = other.first() {
        return Err(one(two_made_it(&server, slip)));
    }
    let mut out = String::new();
    let mut skipped = BTreeSet::new();
    for slip in &missing {
        paint::out(format!("Gets {}", described(slip)));
        bring(&server, &release, &kept, slip, &live_papers, &mut skipped)?;
    }
    if !missing.is_empty() {
        out += "The lines for `drip bug` stay with whoever made a release, because the sources are in them. git has them\n";
    }
    let kept = Kept::read(&release)?;
    let needed = live_files(state, &kept)?;
    let got_modules = modules(&server, &release, &kept, &needed, &mut skipped)?;
    if got_modules > 0 {
        let end = if got_modules == 1 { "" } else { "s" };
        out += &format!("Got {got_modules} more module{end}, for going back\n");
    }
    if !skipped.is_empty() {
        let end = if skipped.len() == 1 { "" } else { "s" };
        out += &format!("Skipped {} pruned old module{end}\n", skipped.len());
    }
    app(&release, &kept, state, &missing)?;
    crate::patches::write(
        &release,
        &kept,
        kept.sent
            .iter()
            .map(|it| (it, kept.history.preview_of(it.number))),
    );
    let (given, lost, gave) = give_back(&server, &release, state, &kept, &needed, restore)?;
    out += &gave;
    let sent: BTreeSet<u64> = kept.sent.iter().map(|it| it.number).collect();
    let only: Vec<u64> = sent
        .iter()
        .filter(|it| !state.slips.contains_key(it))
        .copied()
        .collect();
    if !only.is_empty() {
        let names: Vec<String> = only.iter().map(u64::to_string).collect();
        out += &format!(
            "Release {} is only here. `drip release .. --send` sends it\n",
            names.join(", ")
        );
    }
    let got = list(missing.iter().map(|slip| {
        object(&[
            ("number", slip.number.to_string()),
            ("version", text(&slip.version)),
        ])
    }));
    let json = crate::json::good(&[
        ("got_releases", got),
        ("got_modules", got_modules.to_string()),
        ("skipped_modules", skipped.len().to_string()),
        ("gave_back_files", given.to_string()),
        ("lost_files", lost.to_string()),
        (
            "only_here",
            format!(
                "[{}]",
                only.iter()
                    .map(u64::to_string)
                    .collect::<Vec<_>>()
                    .join(",")
            ),
        ),
    ]);
    if out.is_empty() {
        out += "Everything is here and there\n";
    }
    Ok((out, json))
}

/// Writes one release. Its lists come last, so when this stops in between, it's missing as before.
fn bring(
    server: &Server,
    release: &Path,
    kept: &Kept,
    slip: &Slip,
    live_papers: &BTreeSet<Name>,
    skipped: &mut BTreeSet<Name>,
) -> Result<()> {
    let mut lists: BTreeMap<Name, (List, Vec<u8>)> = BTreeMap::new();
    for it in &slip.lists {
        let bytes = slip
            .list(it.list, |name| {
                server.get(Part::Paper(name)).map_err(|no| no.why)
            })
            .map_err(one)?;
        let list = List::decode(&bytes);
        let list = list.map_err(|why| one(format!("The list {}: {why}", it.list)))?;
        lists.insert(it.list, (list, bytes));
    }
    let mut required = BTreeSet::new();
    for it in &slip.lists {
        let must = match it.went {
            Went::Air(signed) => live_papers.contains(&signed),
            Went::Inside => slip.build.is_some(),
            Went::Past => false,
        };
        if must && let Some((list, _)) = lists.get(&it.list) {
            required.extend(list.files.iter().map(|file| file.name));
            required.extend(list.air_assets.values().map(|asset| asset.name));
        }
    }
    for file in lists.values().flat_map(|(it, _)| &it.files) {
        module(
            server,
            release,
            kept,
            file.name,
            true,
            required.contains(&file.name),
            skipped,
        )?;
    }
    for asset in lists.values().flat_map(|(it, _)| it.air_assets.values()) {
        module(
            server,
            release,
            kept,
            asset.name,
            false,
            required.contains(&asset.name),
            skipped,
        )?;
    }
    if let Some((number, list, native)) = slip.build {
        let builds = release.join("builds");
        let native = server.get(Part::Paper(native))?;
        whole(&builds.join(format!("{number}.native")), &native)?;
        let list = server.get(Part::Paper(list))?;
        whole(&builds.join(format!("{number}.list")), &list)?;
    }
    for &(_, signed) in &slip.ways_back {
        let bytes = server.get(Part::Paper(signed))?;
        let list = unsigned(&bytes).and_then(|it| List::decode(it).ok());
        let list = list.ok_or_else(|| {
            one(format!(
                "The way back from release {} is damaged",
                slip.number
            ))
        })?;
        whole(&back_in(release, &list), &bytes)?;
    }
    let sent = release.join("sent");
    let mut about = format!("version {}\n", slip.version);
    if let Some(back) = slip.back_to {
        about += &format!("back to {back}\n");
    }
    if let Some(slug) = &slip.preview {
        about += &format!("preview {slug}\n");
    }
    if let Some(of) = slip.refresh_of {
        about += &format!("refresh of {of}\n");
    }
    whole(
        &sent.join(format!("{}.about", slip.number)),
        about.as_bytes(),
    )?;
    for (list, bytes) in lists.values() {
        let name = format!("{}-{}.list", list.number, list.made_for);
        whole(&sent.join(name), bytes)?;
    }
    Ok(())
}

/// Gets a module or air asset when it's missing here or damaged. Says whether it was.
/// Old files pruned from the server return 404 and are skipped unless `required` is true.
fn module(
    server: &Server,
    release: &Path,
    kept: &Kept,
    name: Name,
    pack_gz: bool,
    required: bool,
    skipped: &mut BTreeSet<Name>,
) -> Result<bool> {
    if kept.module(name).is_some_and(|it| sha256(&it) == name) {
        return Ok(false);
    }
    match server.get(Part::File(name)) {
        Ok(bytes) => {
            whole(&release.join("server").join(file_path(name)), &bytes)?;
            if pack_gz && let Ok(Some(packed)) = drip_server::pack::pack(&bytes) {
                whole(
                    &release.join("server").join(packed_file_path(name)),
                    &packed,
                )?;
            }
            Ok(true)
        }
        Err(no) if !required && no.status == Some(404) => {
            skipped.insert(name);
            Ok(false)
        }
        Err(no) => Err(no.into()),
    }
}

/// Those of releases that are here already. git often leaves them out.
fn modules(
    server: &Server,
    release: &Path,
    kept: &Kept,
    needed: &BTreeSet<Name>,
    skipped: &mut BTreeSet<Name>,
) -> Result<usize> {
    let mut files: BTreeMap<Name, bool> = BTreeMap::new();
    for list in &kept.sent {
        for file in &list.files {
            files.insert(file.name, true);
        }
        for asset in list.air_assets.values() {
            files.entry(asset.name).or_insert(false);
        }
    }
    let mut count = 0;
    for (name, pack_gz) in files {
        count += usize::from(module(
            server,
            release,
            kept,
            name,
            pack_gz,
            needed.contains(&name),
            skipped,
        )?);
    }
    Ok(count)
}

/// Module and air-asset hashes that the server must keep for channels, waiting releases, or builds.
fn live_files(state: &State, kept: &Kept) -> Result<BTreeSet<Name>> {
    let live_papers = state.live_papers();
    let mut live_lists = BTreeSet::new();
    for (_, slip) in state.slips.values() {
        for listed in &slip.lists {
            let keep = match listed.went {
                Went::Air(signed) => live_papers.contains(&signed),
                Went::Inside => slip.build.is_some(),
                Went::Past => false,
            };
            if keep {
                live_lists.insert(listed.list);
            }
        }
    }
    let mut files = BTreeSet::new();
    for build in &kept.builds {
        files.extend(build.app.list.files.iter().map(|it| it.name));
        files.extend(build.app.list.air_assets.values().map(|it| it.name));
    }
    for list in &kept.sent {
        if live_lists.contains(&sha256(&kept.sent_bytes(list)?)) {
            files.extend(list.files.iter().map(|it| it.name));
            files.extend(list.air_assets.values().map(|it| it.name));
        }
        if let Some(back) = kept.way_back(list)?
            && live_papers.contains(&sha256(&back))
            && let Some(back) = unsigned(&back).and_then(|it| List::decode(it).ok())
        {
            files.extend(back.files.iter().map(|it| it.name));
            files.extend(back.air_assets.values().map(|it| it.name));
        }
    }
    Ok(files)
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
    write(&new.join("release.list"), &kept.build_bytes(build)?)?;
    write(&new.join("second.der"), &state.second)?;
    write(&new.join("version"), slip.version.as_bytes())?;
    kept.replace_app(&new)
}

/// What the server has lost and somebody still has comes back to it. It refuses everything whose SHA-256 isn't right.
/// By default only papers and modules needed by live channels, waiting releases, or builds are checked so pruned old
/// modules are not uploaded back. With `restore`, every release's modules are checked too.
fn give_back(
    server: &Server,
    release: &Path,
    state: &State,
    kept: &Kept,
    needed: &BTreeSet<Name>,
    restore: bool,
) -> Result<(usize, usize, String)> {
    let mut parts: BTreeSet<Part> = BTreeSet::new();
    for (_, slip) in state.slips.values() {
        parts.extend(slip.papers().into_iter().map(Part::Paper));
        if restore {
            let lists = kept.sent.iter().filter(|it| it.number == slip.number);
            for list in lists {
                parts.extend(list.files.iter().map(|it| Part::File(it.name)));
                parts.extend(list.air_assets.values().map(|it| Part::File(it.name)));
            }
        }
    }
    if !restore {
        parts.extend(needed.iter().copied().map(Part::File));
    }
    let lacks = server.lacks(&parts)?;
    if lacks.is_empty() {
        return Ok((0, 0, String::new()));
    }
    let mut here: BTreeMap<Name, Vec<u8>> = BTreeMap::new();
    for path in files_in(release).map_err(one)? {
        if path.extension().is_some_and(|it| it == "gz") {
            continue;
        }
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
    Ok((given, lost, out))
}

/// Never half a file: a new one gets its name when all of it is written.
fn whole(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut name = path.as_os_str().to_os_string();
    name.push(".new");
    let new = std::path::PathBuf::from(name);
    write(&new, bytes)?;
    fs::rename(&new, path).map_err(|error| at(path, error))
}
