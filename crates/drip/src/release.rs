//! `drip release` and `drip keys`. What goes which way is decided by drip-release. This finds out what the app uses and what its
//! build can do, and keeps the files: `docs/release.md` says which.

use crate::android::AND;
use crate::app;
use crate::assets;
use crate::cli::{self, Rollout};
use crate::lists::{
    add_can, add_own, add_part, add_phone, add_prefix, add_saved, all_names, all_sources,
    at_default, phone_name, saved_names,
};
use crate::load;
use crate::native;
use crate::needs::{self, Needs, parts_of};
use crate::older::shown;
use crate::paint;
use crate::partial::{Mix, Mixer};
use crate::rollback::ask;
use crate::run::main_of;
use crate::send::{self, Online, make_waiting};
use crate::server::Server;
use crate::targets;
use drip_code::can::Can;
use drip_code::told::{FIELDS, is_look};
use drip_code::{Checked, Of, Type, check, decode, encode};
use drip_compiler::core_tree::Call;
use drip_compiler::environment::{Entry as EnvEntry, Mode};
use drip_compiler::native::{done, phones};
use drip_compiler::typed::{App, DeclKind, EffectKind, From, Id, opens};
use drip_compiler::{AssetKind, Spot, build_for_prefixes, place, saved, show_place};
use drip_engine::release::{
    AirAsset, Feature, Key, Kind, Lack, List, MAX_SIGNATURE, Name, file_path, is_slug, lacks,
    list_path, packed_file_path, sha256,
};
use drip_release::{
    About, BackTo, Before, Build, History, Keys, Leads, Made, Manifest, Part, Plan, Release, Sent,
    Signed, SignerConfig, Way, WaysBack, class_in, covers, gone, holds, line_for, lost, plan,
    refresh, runs, said_ways_back, sign_ways_back, stays, swapped, version, ways_back, when,
};
use std::cell::RefCell;
use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::iter;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// The app's own code asks for updates, whatever its scripts do.
const FOR_UPDATES: &str = "android.permission.INTERNET";
const FOR_NETWORK_STATE: &str = "android.permission.ACCESS_NETWORK_STATE";

pub type Result<T, E = Vec<String>> = std::result::Result<T, E>;

pub fn keys(it: cli::Keys) -> bool {
    let keys = Keys::new(&folder_of(&it.app.file));
    let done = if it.protect {
        keys.protect()
    } else {
        keys.make_missing(!it.no_passphrase)
    };
    say(done.map_err(one))
}

/// The way back that is signed with a release for the server.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Revert {
    /// To what each phone ran before.
    Before,
    /// To the release inside the app (`--revert-to-app`).
    App,
    /// None (`--no-revert`).
    None,
}

/// What `drip release` and `drip rollback` are asked for besides the app.
pub struct Asked {
    pub tries: bool,
    pub about: About,
    /// Whether it goes to the server, and whether nobody has to be asked before.
    pub send: bool,
    pub yes: bool,
    /// Promote `W09` (missing optional environment name) to an error.
    pub deny_missing: bool,
    /// Put the newest release for the current native build into `release/app` without a new build for the store.
    pub inside: bool,
    /// Show what changed against the previous release (needs no key or server when used alone).
    pub diff: bool,
    /// Include line-by-line unified source diffs with `--diff`.
    pub full: bool,
    /// Give a build that can't run all of the app the files that it can.
    pub partial: bool,
    /// Which way back is signed with it, if any.
    pub revert: Revert,
    /// Only for `drip release --send`, instead of what the channel usually does.
    pub rollout: Rollout,
    /// Optional `--sign-cmd` override (never from project files).
    pub sign_cmd: Option<String>,
    /// Optional `--sign-second-cmd` override (never from project files).
    pub sign_second_cmd: Option<String>,
}

impl Asked {
    pub fn new(doing: &cli::Doing, about: cli::About, rollout: Rollout) -> Result<Asked> {
        let all = About {
            weight: about.weight.map_or(Default::default(), Into::into),
            data: data::read(about.data)?,
            ..About::default()
        };
        Ok(Asked {
            tries: doing.tries,
            about: all,
            send: doing.send,
            yes: doing.yes,
            deny_missing: false,
            inside: false,
            diff: false,
            full: false,
            partial: false,
            revert: Revert::None,
            rollout,
            sign_cmd: None,
            sign_second_cmd: None,
        })
    }
}

pub fn command(it: cli::Release) -> bool {
    paint::json_mode(it.json);
    if it.json && !it.doing.send {
        let errors = one("`--json` works with `--send`".into());
        say(Err(errors.clone()));
        println!("{}", crate::json::failed(&errors));
        return false;
    }
    let (file, manifest) = (it.app.app.file, it.app.manifest);
    let standalone_diff = it.diff
        && !it.doing.send
        && !it.doing.yes
        && !it.inside
        && it.second.is_none()
        && it.sign_second_cmd.is_none();
    let made = Asked::new(&it.doing, it.about, it.rollout).and_then(|asked| {
        let asked = Asked {
            deny_missing: it.strict.on(),
            inside: it.inside,
            diff: it.diff,
            full: it.full,
            partial: it.partial,
            revert: match (it.no_revert, it.revert_to_app) {
                (true, _) => Revert::None,
                (_, true) => Revert::App,
                _ => Revert::Before,
            },
            sign_cmd: it.sign.sign_cmd,
            sign_second_cmd: it.sign_second_cmd,
            ..asked
        };
        if it.refresh {
            make_refresh(&file, Path::new(&manifest), &asked)
        } else {
            let second = it.second.as_deref();
            make(&file, Path::new(&manifest), second, &asked)
        }
    });
    if it.json {
        return match made {
            Ok(text) => {
                let unchanged = text.contains("Nothing has changed since the last release");
                let answer = crate::json::good(&[
                    ("sent", crate::json::sent_releases(&text)),
                    ("unchanged", unchanged.to_string()),
                ]);
                say(Ok(text));
                println!("{answer}");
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
    let good = say(made);
    if good && !it.doing.tries && !standalone_diff {
        if it.doing.send {
            let counts = format!("drip counts {file}");
            let channel = format!("drip channel {file}");
            paint::next(&[
                (&channel, "shows which phones get it, and changes that"),
                (&counts, "shows how many have it, and their bugs"),
            ]);
        } else if Server::is_named(&folder_of(&file)) {
            let send = format!("drip release {file} {manifest} --send");
            paint::next(&[(&send, "brings it to the server")]);
        }
    }
    good
}

pub mod data;

/// In seconds since 1970.
pub fn now() -> u64 {
    let time = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    time.map_or(0, |time| time.as_secs())
}

pub fn say(result: Result<String>) -> bool {
    match &result {
        Ok(text) => paint::out(text.trim_end()),
        Err(problems) => problems.iter().for_each(|it| paint::err(it.trim_end())),
    }
    result.is_ok()
}

pub fn one(why: String) -> Vec<String> {
    vec![why]
}

pub fn folder_of(file: &str) -> PathBuf {
    crate::app::home_of(Path::new(file), &Default::default()).0
}

/// Sending needs a login before anything is built or signed.
pub fn require_login(file: &str, send: bool, tries: bool) -> Result<()> {
    if send && !tries {
        let project = folder_of(file);
        if let Some(server) = Server::of(&project, "")? {
            server.need_login().map_err(|no| one(no.why))?;
        }
    }
    Ok(())
}

fn make(file: &str, manifest_path: &Path, second: Option<&Path>, asked: &Asked) -> Result<String> {
    require_login(file, asked.send, asked.tries)?;
    let tries = asked.tries;
    let standalone_diff =
        asked.diff && !asked.send && !asked.yes && !asked.inside && second.is_none();
    let read_only = tries || standalone_diff;
    let has_rollout = asked.rollout.is_given();
    if !asked.send && has_rollout {
        return Err(one(
            "`--share`, `--for`, `--at` and `--steps` only work with `--send`".into(),
        ));
    }
    let (apps, problems) = load(&[file.to_string()]);
    let Some(app) = apps.first().filter(|_| problems.is_empty()) else {
        return Err(problems);
    };
    // Check with environment inputs; promote W09 when asked, and track optional omissions.
    let (typed, check_errors) = app.check_with(Mode::Build, asked.deny_missing);
    let mut missing_optional = vec![];
    for error in &check_errors {
        if !error.warning || error.code == "W10" {
            paint::err(shown(app, error));
        }
        if error.warning && error.code == "W09" {
            let shown = app.shown_for(error);
            let name = shown
                .get(error.file)
                .and_then(|(_, text)| text.get(error.span.start..error.span.end))
                .unwrap_or("")
                .to_string();
            if !name.is_empty() {
                missing_optional.push(name);
            }
        }
    }
    let mut typed = typed.ok_or(vec![])?;
    let (env_entries, _, _) = app.env_entries(Mode::Build, asked.deny_missing);
    typed.asks_user = needs::asked(app, &typed)?;
    targets::one_release(app)?;
    let manifest = Manifest::read(&read(manifest_path)?);
    let manifest = manifest.map_err(|why| one(format!("{}: {why}", manifest_path.display())))?;
    let scripts = Scripts::new(app, &typed, &manifest)?;
    let project = &app.folder;
    let signer = SignerConfig::from_cli(asked.sign_cmd.clone(), asked.sign_second_cmd.clone())
        .map_err(one)?;
    let keys = Keys::new(project).with_signer(signer);
    let local_kept = Kept::read(&project.join("release"))?;
    let use_second = second.is_some()
        || keys.has_explicit_second_cmd()
        || (keys.has_second_cmd()
            && local_kept.last_key().is_some_and(|last| {
                keys.first_public_without_prompt()
                    .ok()
                    .flatten()
                    .is_some_and(|public| public != last.public)
            }));
    let command = format!("{file} {}", manifest_path.display());
    let (kept, mut online) = if asked.diff && !asked.send {
        // `--diff` without `--send` is local and needs no server or git fetch.
        (local_kept, None)
    } else {
        send::begin(project, &manifest.app, &command, asked.send, &keys)?
    };
    let about = &About {
        restore: kept.restore()?,
        ..asked.about.clone()
    };
    let has_server = online.is_some();
    let mut send = online.as_mut().filter(|_| asked.send);
    let (env_report, env_diff) = check_env_changes(&kept, &env_entries)?;

    let no_key = no_key(file);
    let has_key = keys.can_sign_first();
    // Only the first store build has no earlier phones to sign for. Sending its slip still needs the private key.
    let key = if !has_key
        && !asked.send
        && !use_second
        && kept.builds.is_empty()
        && kept.sent.is_empty()
        && let Some(public) = keys.build_public().map_err(one)?
    {
        Key { turn: 0, public }
    } else if asked.inside && !has_key && !use_second && kept.last_key().is_some() {
        // Refreshing `release/app` from an already-signed release needs no private key.
        kept.key_for(&keys, file, false, true)?
    } else {
        kept.key_for(&keys, file, use_second, read_only)?
    };
    let now = scripts.build(&manifest, key)?;
    let warnings = scripts.permissions(&now.list, &manifest)?;

    // One that went back or refreshed has nothing that an older one hasn't, and its number would make old names look newer than they are.
    let old =
        || {
            let inside = kept.builds.iter().map(|build| &build.app.list);
            let sent = kept.sent.iter();
            inside.chain(sent.filter(|it| {
                !kept.history.went_back(it.number) && !kept.history.is_refresh(it.number)
            }))
        };
    let mut in_source = List::default();
    let all_saved = saved(&typed);
    add_saved(&mut in_source, &typed, &all_saved);
    let there = in_source.saved.keys().cloned().chain(all_sources(&typed));
    let gone = gone(&there.collect(), old(), &kept.gone);
    let mixer = Mixer {
        file,
        app,
        manifest: &manifest,
        kept: &kept,
        deny_missing: asked.deny_missing,
    };
    let mut mixes: Vec<Mix> = vec![];
    let mut may_be_partial = false;
    let plan = plan(
        &kept.builds,
        &now,
        &kept.sent,
        &kept.history,
        self::now(),
        about,
        |can, who| {
            let with_gone = |mut made: Made| {
                // It has those already that it reads under a new name itself.
                made.list.gone.extend(gone.iter().cloned());
                made
            };
            if let Some(made) = scripts.take_cached(can) {
                return Ok(with_gone(made));
            }
            let made = scripts.compile(can, who);
            let stuck = match &made {
                Ok(it) => scripts.stuck(can, it),
                Err(stuck) => Some(stuck.clone()),
            };
            let Some(stuck) = stuck else {
                return Ok(with_gone(made?.made));
            };
            if !asked.partial {
                may_be_partial = true;
                return match made {
                    Ok(it) => Ok(with_gone(it.made)),
                    Err(it) => Err(format!(
                        "{}\n  Or: add `--partial`, and {who} gets the files that it can run",
                        it.why
                    )),
                };
            }
            let lacks = stuck.reasons();
            match mixer.mix(can, who, stuck) {
                Ok(mut mix) => {
                    let mut made = std::mem::take(&mut mix.made);
                    made.list
                        .gone
                        .extend(crate::release::gone(&mix.there, old(), &kept.gone));
                    if let Some(part) = &mut made.part {
                        part.lacks = lacks;
                    }
                    let lines = std::mem::take(&mut mix.lines);
                    scripts.lines.borrow_mut().extend(lines);
                    mixes.push(mix);
                    Ok(made)
                }
                Err(why) => {
                    let mut lacks = lacks;
                    lacks.push(format!("no part of the app fits either: {why}"));
                    Ok(Made {
                        part: Some(Part {
                            lacks,
                            ..Part::default()
                        }),
                        ..Made::default()
                    })
                }
            }
        },
    )?;
    // A source that is still there, but holds nothing of the app any more, lost only a field. That needs no word for any `saved`.
    let mut may_go = kept.gone.clone();
    may_go.extend(all_sources(&typed));
    let moved = kept.moved();
    let mut lost = lost(&in_source, old(), &may_go, &moved);
    let names = all_saved.iter();
    let names: Vec<_> = names.map(|it| saved_names(&typed, it.id)).collect();
    lost.extend(swapped(names.iter(), old()));
    if !lost.is_empty() {
        return Err(lost);
    }
    let mut said = plan.to_string() + &warnings;
    said += &scripts.asset_warnings();
    said += &env_report;
    if !missing_optional.is_empty() {
        let label = if missing_optional.len() == 1 {
            "name is"
        } else {
            "names are"
        };
        said += &format!(
            "Warning: optional environment {label} not set (will be `nil`): {}\n",
            missing_optional.join(", ")
        );
    }
    // Phones with a mix can still have the older name after this release.
    let is_older = |name: &String| mixes.iter().any(|it| it.there.contains(name));
    let since = plan.number + u64::from(names.iter().flat_map(|it| &it[1..]).any(is_older));
    said += &stays(names.iter(), old(), &moved, since);
    if may_be_partial {
        said += "`--partial` would give older builds the files that they can run\n";
    }
    let mut failed = false;
    for mix in &mixes {
        let tried = mix.try_tests();
        failed |= !tried.failed.is_empty();
        said += &tried.to_string();
    }
    if failed && asked.yes {
        return Err(vec![
            said,
            "Nothing is signed or written, because a test failed with the older files\n  Fix: repair it, or leave `--yes` out and say yes yourself".into(),
        ]);
    }
    if asked.diff {
        said += &crate::diff::show(
            &kept,
            &plan,
            &scripts.lines.borrow(),
            about,
            &env_diff,
            asked.full,
        );
    }
    let air = plan.groups.iter().filter_map(|group| match &group.way {
        Way::Air(release) => Some(&**release),
        _ => None,
    });
    let air: Vec<&Release> = air.collect();
    let is_new = !air.is_empty() || plan.store.is_some();
    let rollout = match send.as_deref() {
        Some(online) if has_rollout => {
            if air.is_empty() {
                return Err(one(
                    "`--share`, `--for`, `--at` and `--steps` only count for releases over the air"
                        .into(),
                ));
            }
            Some(online.resolve_rollout(
                asked.rollout.share.as_deref(),
                asked.rollout.rule.as_deref(),
                asked.rollout.steps.as_deref(),
                asked.rollout.at.as_deref(),
                self::now(),
            )?)
        }
        _ => None,
    };
    if let Some(online) = send.as_deref() {
        said += &online.will(
            is_new.then_some((plan.number, None, None, !air.is_empty())),
            rollout.as_ref(),
        )?;
        said += &online.same_as_taken_back(&kept, &air);
    }
    let ways = |online: Option<&Online>| {
        let find = |it| kept.ways_back(&plan, asked.revert, None, it);
        online.map_or_else(WaysBack::new, find)
    };
    let mut back = ways(send.as_deref());
    said += &said_ways_back(&back, plan.number, &kept.history);
    if read_only {
        if tries {
            if asked.inside
                && plan.store.is_none()
                && let Some(newest) = kept.builds.iter().max_by_key(|build| build.number)
            {
                let target = air_for(newest, &air).map(|it| &it.list);
                let latest =
                    target.unwrap_or_else(|| latest_for_inside(newest, &kept.sent, &kept.history));
                let ver = if target.is_some() {
                    plan.version.clone()
                } else {
                    kept.version_of(newest, latest.number)
                };
                said += &format!(
                    "{} would get release {} (Drip build {}, version {ver})\n",
                    kept.folder.join("app").display(),
                    latest.number,
                    newest.number
                );
            }
            said += "This was only a try: nothing is signed or written\n";
            if !has_key && !(asked.inside && !is_new) {
                said += &no_key;
            }
        }
        return Ok(said);
    }
    if is_new && !has_key && !(plan.store.is_some() && air.is_empty() && !asked.send) {
        return Err(one(no_key));
    }
    let mut to = kept.folder.clone();
    if let Some(online) = send.as_deref_mut() {
        if !is_new && !online.has_unsent() {
            if asked.inside {
                said += &refresh_inside(&kept, &to, None, &plan.version, &keys)?;
            }
            return Ok(said);
        }
        paint::out(said.trim_end());
        said.clear();
        if !asked.yes {
            ask("Send it?")?;
        }
        online.confirmed(&kept, &command, None)?;
        if !is_new && !online.has_unsent() {
            return Ok(said);
        }
        // Only now it may be known what the server has taken back.
        let known = ways(Some(online));
        if known != back {
            said += &said_ways_back(&known, plan.number, &kept.history);
            back = known;
        }
    } else if is_new && !asked.yes {
        paint::out(said.trim_end());
        said.clear();
        ask(&format!("Sign and write release {}?", plan.number))?;
    }
    if !is_new && asked.inside && send.is_none() {
        said += &refresh_inside(&kept, &to, None, &plan.version, &keys)?;
        return Ok(said);
    }
    let signed = if use_second {
        plan.sign_new_key(&keys, second, &kept.builds)
    } else {
        plan.sign(&keys, &kept.builds)
    };
    let signed = signed.map_err(one)?;
    let back = sign_ways_back(&back, &keys, &plan, &kept.builds).map_err(one)?;
    if send.is_some() && is_new {
        to = make_waiting(project)?;
        write_ways_back(&to, plan.number, &back)?;
    }

    // What was sent is noted last. If this stops before, the same release is made again.
    let turn = now.list.key.turn;
    // With a new key, every phone that still has an older one has to find it.
    let turns = if use_second { 0..turn } else { turn..turn + 1 };
    let serves = serve(&to, &air, &signed, turns)?;
    if send.is_none() {
        said += &serves;
    }
    let mut build_list = vec![];
    if let Some(store) = &plan.store {
        build_list = bytes_of(&list_inside(&now.list, &store.inside.list)?)?;
        let inside = to.join("app");
        if inside.exists() {
            kept.keep_modules()?;
            fs::remove_dir_all(&inside).map_err(|error| at(&inside, error))?;
        }
        write_modules(&inside, &store.inside)?;
        if !store.inside.air_assets.is_empty() {
            write_air_assets(&to.join("server"), &store.inside)?;
        }
        write(&inside.join("release.list"), &build_list)?;
        write(
            &inside.join("second.der"),
            &keys.second_public().map_err(one)?,
        )?;
        write(&inside.join("version"), plan.version.as_bytes())?;
        said += &format!(
            "{} goes into the app for the store (Drip build {}, version {}). Android takes `versionCode` and `versionName` from the manifest\n",
            kept.folder.join("app").display(),
            store.build,
            plan.version
        );
    } else if asked.inside {
        let newest = kept.builds.iter().max_by_key(|build| build.number);
        let fresh = newest.and_then(|build| air_for(build, &air));
        said += &refresh_inside(&kept, &to, fresh, &plan.version, &keys)?;
    }
    let inside = plan.store.iter().map(|store| &store.inside);
    let releases: Vec<&Release> = air.into_iter().chain(inside).collect();
    if !releases.is_empty() {
        let sent = Sent {
            version: plan.version.clone(),
            back_to: None,
            preview: None,
            refresh_of: None,
        };
        let lines = scripts.lines.borrow();
        note(&to, &sent, &releases, |release| {
            release
                .modules
                .keys()
                .next()
                .and_then(|module| lines.get(module).cloned())
        })?;
        if !env_entries.is_empty() {
            write_env_hashes(&to, plan.number, &env_entries)?;
        }
    }
    if let Some(store) = &plan.store {
        let native = now.native.iter();
        let native: String = native.map(|(name, it)| format!("{name} {it}\n")).collect();
        let builds = to.join("builds");
        write(
            &builds.join(format!("{}.native", store.build)),
            native.as_bytes(),
        )?;
        write(&builds.join(format!("{}.list", store.build)), &build_list)?;
    }
    match send {
        Some(online) => {
            said += &online.send(
                project,
                &kept,
                &now.list.key,
                second,
                use_second,
                rollout.as_ref(),
            )?
        }
        None if has_server && is_new => {
            said += "It isn't on the server. `drip release .. --send` sends it\n";
        }
        None => {}
    }
    crate::patches::write(
        &kept.folder,
        &kept,
        releases.iter().map(|it| (&it.list, None)),
    );
    Ok(said)
}

/// `drip release --refresh`: re-signs the current release of each build group with the next
/// release number and a fresh date, without recompiling scripts.
fn make_refresh(file: &str, manifest_path: &Path, asked: &Asked) -> Result<String> {
    require_login(file, asked.send, asked.tries)?;
    let project = &folder_of(file);
    let manifest = Manifest::read(&read(manifest_path)?);
    let manifest = manifest.map_err(|why| one(format!("{}: {why}", manifest_path.display())))?;
    let signer = SignerConfig::from_cli(asked.sign_cmd.clone(), None).map_err(one)?;
    let keys = Keys::new(project).with_signer(signer);
    let command = format!("{file} {}", manifest_path.display());
    let (kept, mut online) = send::begin(project, &manifest.app, &command, asked.send, &keys)?;
    let last = kept.history.last().ok_or_else(|| {
        one("Nothing was released here yet, so there is nothing to refresh".into())
    })?;
    match &online {
        Some(online) if !online.deferred() => online.check_refresh(kept.history.code_of(last))?,
        _ if !asked.send && !asked.tries && Server::is_named(project) => {
            return Err(one("Can't check for a rollout. Use `--send` or put a login in `.keys/login` and try again".into()));
        }
        _ => {}
    }
    if let Some(other) = kept.sent.iter().find(|it| it.app != manifest.app) {
        return Err(one(format!(
            "{} is for {}, and the releases here are for {}",
            manifest_path.display(),
            manifest.app,
            other.app
        )));
    }
    let key = kept.key_for(&keys, file, false, asked.tries)?;
    let made_at = self::now();
    let module = |name| {
        kept.module(name).ok_or_else(|| {
            let path = file_path(name);
            let folder = project.join("release");
            format!(
                "A module isn't here: {}\n  Fix: copy it from the web server, where it's `{path}`, or run `drip sync`",
                folder.join("server").join(&path).display()
            )
        })
    };
    let refreshed = refresh(
        &kept.builds,
        &key,
        &kept.sent,
        &kept.history,
        made_at,
        &asked.about.data,
        module,
    )?;
    let air: Vec<&Release> = refreshed
        .plan
        .groups
        .iter()
        .filter_map(|group| match &group.way {
            Way::Air(release) => Some(&**release),
            _ => None,
        })
        .collect();
    if air.is_empty() {
        return Err(one("No app build has a release to refresh".into()));
    }
    let has_server = online.is_some();
    let mut send = online.as_mut().filter(|_| asked.send);
    let mut said = format!(
        "Release {}, version {}, refreshes release {} (version {}) with date {}\n{}",
        refreshed.plan.number,
        refreshed.plan.version,
        refreshed.of,
        kept.history.version(refreshed.of),
        when(made_at),
        refreshed.plan
    );
    if let Some(online) = send.as_deref() {
        said += &online.will(
            Some((refreshed.plan.number, None, Some(refreshed.of), true)),
            None,
        )?;
    }
    let ways = match send {
        Some(ref it) => kept.ways_back(&refreshed.plan, asked.revert, Some(refreshed.of), it),
        None => WaysBack::new(),
    };
    said += &said_ways_back(&ways, refreshed.plan.number, &kept.history);
    if asked.tries {
        said += "This was only a try: nothing is signed or written\n";
        if !keys.can_sign_first() {
            said += &no_key(file);
        }
        return Ok(said);
    }
    if !keys.can_sign_first() {
        return Err(one(no_key(file)));
    }
    paint::out(said.trim_end());
    said.clear();
    if !asked.yes {
        if send.is_some() {
            ask("Send it?")?;
        } else {
            ask(&format!(
                "Sign and write release {}?",
                refreshed.plan.number
            ))?;
        }
    }
    if let Some(online) = send.as_deref_mut() {
        online.confirmed(&kept, &command, Some(refreshed.of))?;
    }
    let signed = refreshed.plan.sign(&keys, &kept.builds).map_err(one)?;
    let back = sign_ways_back(&ways, &keys, &refreshed.plan, &kept.builds).map_err(one)?;
    let to = match send.as_deref() {
        Some(_) => make_waiting(project)?,
        None => kept.folder.clone(),
    };
    let serves = serve(&to, &air, &signed, key.turn..key.turn + 1)?;
    write_ways_back(&to, refreshed.plan.number, &back)?;
    if send.is_none() {
        said += &serves;
    }
    let sent = Sent {
        version: refreshed.plan.version.clone(),
        back_to: None,
        preview: None,
        refresh_of: Some(refreshed.of),
    };
    note(&to, &sent, &air, |release| {
        let source = refreshed.sources.get(&release.list.made_for)?;
        fs::read(kept.lines_of(source)).ok()
    })?;
    match send {
        Some(online) => said += &online.send(project, &kept, &key, None, false, None)?,
        None if has_server => {
            said += "It isn't on the server. `drip release .. --send` sends it\n";
        }
        None => {}
    }
    Ok(said)
}

/// The release with a module that belongs inside `build`: what it runs now, or the build's own
/// inside release when the newest release for it is `to_app` (which carries no module).
/// Previews are always excluded via [`runs`].
pub fn latest_for_inside<'a>(build: &'a Build, past: &'a [List], history: &History) -> &'a List {
    let latest = runs(build, past, history);
    if latest.to_app {
        &build.app.list
    } else {
        latest
    }
}

/// The list that an app build carries: all that it can do, and the release inside it.
/// Refuses a `to_app` list or one without modules, which can never run inside an app.
pub fn list_inside(can: &List, release: &List) -> Result<List> {
    if release.to_app || release.files.is_empty() {
        return Err(one(format!(
            "Release {} has no module of its own, so it can't go inside an app",
            release.number
        )));
    }
    let mut list = release.clone();
    list.features.clone_from(&can.features);
    list.permissions.clone_from(&can.permissions);
    list.types.extend(can.types.clone());
    Ok(list)
}

fn air_for<'a>(build: &Build, air: &[&'a Release]) -> Option<&'a Release> {
    let short = build.app.list.short_name();
    air.iter().copied().find(|it| it.list.made_for == short)
}

/// Writes `builds/<build>.inside` atomically (`.new` then rename) with sorted, unique release
/// numbers, one per line. Called before replacing `release/app` so a stop in the middle never
/// leaves `release/app` holding an unrecorded release.
fn record_inside(folder: &Path, build: &Build, number: u64) -> Result<()> {
    if number == build.app.list.number {
        return Ok(());
    }
    let mut all: BTreeSet<u64> = build.insides.iter().copied().collect();
    all.insert(number);
    let text: String = all.into_iter().map(|it| format!("{it}\n")).collect();
    let path = folder.join(format!("builds/{}.inside", build.number));
    let new = path.with_extension("inside.new");
    write(&new, text.as_bytes())?;
    fs::rename(&new, &path).map_err(|error| at(&path, error))
}

/// Puts the newest release for the newest native build into `release/app` without making a new build for the store.
fn refresh_inside(
    kept: &Kept,
    to: &Path,
    fresh: Option<&Release>,
    fresh_version: &str,
    keys: &Keys,
) -> Result<String> {
    let Some(build) = kept.builds.iter().max_by_key(|build| build.number) else {
        return Err(one(format!(
            "There is no app for the store in {} yet. `drip release` makes it",
            kept.folder.display()
        )));
    };
    let latest = fresh
        .map(|it| &it.list)
        .unwrap_or_else(|| latest_for_inside(build, &kept.sent, &kept.history));
    let inside_list = list_inside(&build.app.list, latest)?;
    let inside_bytes = bytes_of(&inside_list)?;
    let ver = match fresh {
        Some(_) => fresh_version.to_string(),
        None => kept.version_of(build, latest.number),
    };
    let current = kept.folder.join("app");
    let needs_record =
        latest.number != build.app.list.number && !build.insides.contains(&latest.number);
    if to == kept.folder && current.join("release.list").exists() && !needs_record {
        let same_list =
            fs::read(current.join("release.list")).ok().as_deref() == Some(&inside_bytes);
        let same_files = latest.files.iter().all(|file| {
            fs::read(current.join(file_path(file.name)))
                .ok()
                .is_some_and(|bytes| sha256(&bytes) == file.name)
        });
        let same_ver = fs::read(current.join("version")).ok().as_deref() == Some(ver.as_bytes());
        if same_list && same_files && same_ver {
            return Ok(format!(
                "{} already has release {} (Drip build {}, version {ver})\n",
                current.display(),
                latest.number,
                build.number
            ));
        }
    }
    let second = if current.join("second.der").exists() {
        read(&current.join("second.der"))?
    } else {
        keys.second_public().map_err(one)?
    };
    let target = if to == kept.folder {
        kept.folder.join("waiting-app")
    } else {
        to.join("app")
    };
    if target.exists() {
        fs::remove_dir_all(&target).map_err(|error| at(&target, error))?;
    }
    if let Some(fresh) = fresh {
        write_modules(&target, fresh)?;
    } else {
        for file in &latest.files {
            let bytes = kept.module(file.name).filter(|it| sha256(it) == file.name);
            let bytes = bytes.ok_or_else(|| one(format!("The module {} isn't here", file.name)))?;
            write(&target.join(file_path(file.name)), &bytes)?;
        }
    }
    write(&target.join("release.list"), &inside_bytes)?;
    write(&target.join("second.der"), &second)?;
    write(&target.join("version"), ver.as_bytes())?;
    // Record first, then replace `release/app` (or stage in `waiting/builds` for `move_in`).
    record_inside(to, build, latest.number)?;
    if to == kept.folder {
        kept.replace_app(&target)?;
    }
    Ok(format!(
        "{} now has release {} (Drip build {}, version {ver}) for the same native code\n",
        current.display(),
        latest.number,
        build.number
    ))
}

/// What the engine has to do for `if has canvas` and the like, by the [name](Can::key) of that. Behind `has look.` is the name of a look.
const GUARDS: [(&str, &[&str]); 35] = [
    ("canvas", &["draw.canvas", "draw.shapes"]),
    ("joined", &["draw.joined"]),
    ("capture", &["screen.capture", "screen.captured"]),
    ("labels", &["draw.labels", "draw.anchors"]),
    ("arranged", &["draw.arranged", "draw.placed"]),
    ("shader", &["shader.def", "look fill 1"]),
    ("hold", &["draw.hold"]),
    ("touch", &["draw.touch"]),
    ("tap_twice", &["draw.tap_twice"]),
    ("carry", &["draw.carry"]),
    ("takes", &["draw.takes"]),
    ("strokes", &["draw.strokes"]),
    ("slip", &["draw.slip", "slip.show"]),
    ("slip.first", &["draw.slip 3"]),
    ("slip.stay", &["draw.slip 4"]),
    ("shared.above", &["look above_flights"]),
    ("drag.part", &["draw.drag 12"]),
    ("pager.scroll", &["draw.pages 10"]),
    ("Display.use", &["display.size"]),
    ("Size.Least", &["look width 0 4", "look height 0 4"]),
    ("edges", &["window.edges"]),
    ("behind_bars", &["draw.behind_bars"]),
    ("in_sight", &["draw.in_sight"]),
    ("sized", &["draw.sized"]),
    ("clipped", &["draw.clipped", "draw.outline"]),
    ("on.back", &["on.back"]),
    ("scroll.past", &["on.past"]),
    ("scroll.turned", &["on.turned"]),
    ("scroll.show", &["scroll.show"]),
    ("scroll.clip_cross", &["draw.scroll 4"]),
    ("scroll.inset", &["scroll.show 4"]),
    ("scroll.bars", &["draw.scroll 5", "draw.list 8"]),
    (
        "input.selection",
        &[
            "draw.input 18",
            "draw.input 19",
            "draw.input 20",
            "draw.input 21",
            "draw.input 22",
        ],
    ),
    ("paragraph.pictures", &["draw.paragraph 2"]),
    ("selectable", &["draw.text 4", "draw.paragraph 3"]),
];

/// What to write behind `if has` for an engine without this.
fn guard_of(it: &Can) -> Option<String> {
    let key = it.key();
    let named = GUARDS.iter().find(|(_, needs)| needs.contains(&&*key));
    match *it {
        _ if named.is_some() => named.map(|it| it.0.into()),
        Can::Look(id, 0, None) if is_look(id) => {
            Some(format!("look.{}", FIELDS[usize::from(id)].name))
        }
        _ => None,
    }
}

/// The app with what its plugins need.
pub(crate) struct Scripts<'a> {
    app: &'a app::App,
    typed: &'a App,
    /// Where it starts.
    main: Id,
    /// Which plugin does the work of an effect in native code, by its file.
    doers: BTreeMap<Id, usize>,
    /// The native views with their plugins, such as `maps.Map`.
    views: BTreeMap<String, usize>,
    /// The permissions that a part of an effect needs, or a native view.
    permissions: HashMap<Needs, Vec<String>>,
    /// The permissions that the plugins themselves bring.
    brought: BTreeSet<String>,
    native: BTreeMap<String, Name>,
    /// What scripts may name of Android, and what this app allows of it.
    names: Option<needs::Android>,
    /// Which line each instruction comes from, for each module that was made.
    pub(crate) lines: RefCell<BTreeMap<Name, Vec<u8>>>,
    /// Cached compilation from `permissions()`, keyed by capability `short_name()`, so `plan()` doesn't compile the same build twice.
    cached: RefCell<Option<(String, Made)>>,
    /// Warnings for fonts, pictures or icons whose name is worked out at runtime.
    asset_warnings: RefCell<BTreeSet<String>>,
    /// What the app made with a word and its finished manifest doesn't have.
    later: Vec<String>,
    /// Pictures opted into downloading on demand via `release/air_assets`.
    air_config: assets::AirAssetsConfig,
    air_files: BTreeMap<String, (AirAsset, Vec<u8>)>,
}

/// Something in the scripts that needs a permission.
struct Use {
    name: String,
    permission: String,
    place: Spot,
}

pub(crate) struct Compiled {
    pub(crate) made: Made,
    needs: Vec<Use>,
    assets: Vec<(AssetKind, String, Spot)>,
    /// The file that uses each of these.
    spots: BTreeMap<Feature, usize>,
}

/// Why the scripts can't be made for a build.
#[derive(Clone, Debug)]
pub(crate) struct Stuck {
    /// For people, with the lines in the source.
    pub(crate) why: String,
    /// The same in short, each with the file that it's about when that is known.
    pub(crate) parts: Vec<(Option<usize>, String)>,
}

impl Stuck {
    /// Each reason once.
    pub(crate) fn reasons(&self) -> Vec<String> {
        let mut all: Vec<String> = vec![];
        for (_, why) in &self.parts {
            if !all.contains(why) {
                all.push(why.clone());
            }
        }
        all
    }
}

impl std::convert::From<Stuck> for String {
    fn from(it: Stuck) -> String {
        it.why
    }
}

impl std::convert::From<String> for Stuck {
    fn from(why: String) -> Stuck {
        let parts = vec![(None, why.clone())];
        Stuck { why, parts }
    }
}

impl<'a> Scripts<'a> {
    pub(crate) fn new(app: &'a app::App, typed: &'a App, manifest: &Manifest) -> Result<Self> {
        Self::made(app, typed, manifest, false)
    }

    /// The same for an app with older files. What its plugins say about their native code belongs to the new files, and the build that
    /// it's for has the older code.
    pub(crate) fn older(app: &'a app::App, typed: &'a App, manifest: &Manifest) -> Result<Self> {
        Self::made(app, typed, manifest, true)
    }

    fn made(app: &'a app::App, typed: &'a App, manifest: &Manifest, older: bool) -> Result<Self> {
        let main = main_of(app, typed).map_err(one)?;
        let (code, missing) = native::find(app, typed);
        if !missing.is_empty() && !older {
            return Err(missing);
        }
        // One that answers in Drip needs nothing of the build but the effects that it uses itself.
        let doers: BTreeMap<Id, usize> = code.kotlin.into_iter().chain(code.rust).collect();
        let engine = Name::read(env!("DRIP_ENGINE")).expect("the build script wrote it");
        let air_config = assets::read_air_config(&app.folder)?;
        let air_files = assets::read_air_files(&app.folder, &air_config)?;
        let mut scripts = Scripts {
            app,
            typed,
            main,
            doers,
            views: code.views,
            permissions: HashMap::new(),
            brought: BTreeSet::new(),
            native: BTreeMap::from([("engine".into(), engine)]),
            names: needs::names(typed, code.folders.iter()).map_err(one)?,
            lines: RefCell::default(),
            cached: RefCell::default(),
            asset_warnings: RefCell::default(),
            later: vec![],
            air_config,
            air_files,
        };
        let mut problems = vec![];
        if !scripts.air_config.paths.is_empty() {
            for used in drip_compiler::non_image_pictures(typed) {
                if scripts.air_config.paths.contains(&used.path) {
                    let why = format!(
                        "`{}` is in `release/air_assets`, so {} can't read it; only `image` on a screen loads pictures over the air",
                        used.path, used.where_used
                    );
                    let fix = format!(
                        "take `{}` out of `release/air_assets` so it stays in the app",
                        used.path
                    );
                    problems.push(scripts.with_fix(used.place, &why, &fix));
                }
            }
        }
        for error in scripts.names.iter().flat_map(|it| it.unsaid(typed)) {
            let fix = error.fix.unwrap_or_default();
            let place = Spot {
                file: error.file,
                span: error.span,
                ..Spot::default()
            };
            problems.push(scripts.with_fix(place, &error.message, &fix));
        }
        for (file, native) in &code.folders {
            if let Err(why) = scripts.plugin(*file, native, manifest) {
                problems.extend(why);
            }
        }
        // What a plugin does in Drip needs the same of the phone as in native code.
        let files: BTreeSet<usize> = done(typed).into_iter().map(|it| it.1).collect();
        for file in files {
            let native = needs::native(app, file).filter(|_| !code.folders.contains_key(&file));
            if let Some(Err(why)) = native.map(|it| scripts.wants(file, &it, manifest)) {
                problems.extend(why);
            }
        }
        if problems.is_empty() || older {
            // `drip native` has no manifest to look at yet.
            if !manifest.app.is_empty() && !older {
                scripts.later = native::not_there(typed, &code.folders, manifest).map_err(one)?;
            }
            Ok(scripts)
        } else {
            Err(problems)
        }
    }

    /// Reads what one plugin says that it needs: the oldest Android, and permissions for what it does.
    fn wants(&mut self, file: usize, native: &Path, manifest: &Manifest) -> Result<Option<u32>> {
        let name = &self.app.files[file].name;
        let (path, plugin) = needs::read(native).map_err(one)?;
        if let Some(oldest) = plugin.oldest.filter(|&it| it > manifest.oldest) {
            return Err(one(format!(
                "The plugin `{name}` needs Android {oldest}, and the app also runs on {}\n  Fix: write `android:minSdkVersion=\"{oldest}\"` in AndroidManifest.xml, or take the plugin out",
                manifest.oldest
            )));
        }
        for (part, permission) in needs::uses(self.typed, file, &path, &plugin).map_err(one)? {
            let all = self.permissions.entry(part).or_default();
            // The app runs on no phone where it's needed.
            if permission
                .up_to
                .is_none_or(|newest| newest >= manifest.oldest)
            {
                all.push(permission.listed());
            }
        }
        Ok(plugin.oldest)
    }

    /// Reads what one plugin with native code brings.
    fn plugin(&mut self, file: usize, native: &Path, manifest: &Manifest) -> Result<()> {
        let oldest = self.wants(file, native, manifest)?;
        let name = &self.app.files[file].name;
        if let Some((at, part)) = native::manifest_of(native).map_err(one)? {
            let permissions = part.permissions.iter().filter(|it| !manifest.has(it));
            let parts = part.parts.difference(&manifest.parts);
            let mut missing: Vec<String> = permissions.chain(parts).cloned().collect();
            // `drip native` has no manifest to look at yet.
            if !missing.is_empty() && !manifest.app.is_empty() {
                missing.sort();
                return Err(one(format!(
                    "The plugin `{name}` needs what is in {}, and AndroidManifest.xml has no {}\n  \
                     Fix: let the build of the app merge the `AndroidManifest.xml` that `drip native` writes",
                    at.display(),
                    missing.join(", ")
                )));
            }
            self.brought.extend(part.permissions);
        }
        for (at, part) in native::conditional_manifests(self.typed, native).map_err(one)? {
            let permissions = part.permissions.iter().filter(|it| !manifest.has(it));
            let parts = part.parts.difference(&manifest.parts);
            let mut missing: Vec<String> = permissions.chain(parts).cloned().collect();
            if !missing.is_empty() && !manifest.app.is_empty() {
                missing.sort();
                return Err(one(format!(
                    "The plugin `{name}` needs what is in {}, and AndroidManifest.xml has no {}\n  \
                     Fix: let the build of the app merge the `AndroidManifest.xml` that `drip native` writes",
                    at.display(),
                    missing.join(", ")
                )));
            }
            self.brought.extend(part.permissions);
        }
        let mut all = format!("oldest {oldest:?}\n");
        for file in native::files_in(native).map_err(one)? {
            let name = file
                .strip_prefix(native)
                .unwrap_or(&file)
                .display()
                .to_string();
            all += &format!("{name} {}\n", sha256(&read(&file)?));
        }
        self.native.insert(name.clone(), sha256(all.as_bytes()));
        Ok(())
    }

    /// The app as it would be built now.
    pub(crate) fn build(&self, manifest: &Manifest, key: Key) -> Result<drip_release::App> {
        let mut list = List {
            app: manifest.app.clone(),
            key,
            permissions: manifest.permissions.clone(),
            ..List::default()
        };
        add_own(&mut list, Kind::Code, drip_code::FORMAT.to_string());
        Can::all().iter().for_each(|can| add_can(&mut list, can));
        let views = phones(self.typed).0.into_iter();
        for view in views.filter(|it| self.views.contains_key(&phone_name(self.typed, it))) {
            add_phone(&mut list, self.typed, &view);
        }
        for (id, decl) in self.typed.decls.iter().enumerate() {
            let language = self.typed.files[decl.file].from == From::Language;
            if self.doers.contains_key(&id) || language {
                for (id, part) in parts_of(self.typed, id) {
                    add_part(&mut list, self.typed, id, part);
                }
            }
        }
        let bundled = assets::in_folder_excluding(&self.app.folder, &self.air_config.paths)?;
        for name in bundled.keys() {
            add_own(&mut list, Kind::Asset, name.clone());
        }
        for name in self.names.iter().flat_map(|it| &it.allowed) {
            add_own(&mut list, Kind::Android, name.clone());
        }
        for name in self.names.iter().flat_map(needs::Android::classes) {
            add_own(&mut list, Kind::Extends, name.clone());
        }
        let mut native = self.native.clone();
        if let Some(hash) = assets::hash(&bundled) {
            native.insert("assets".into(), hash);
        }
        Ok(drip_release::App { list, native })
    }

    /// Makes the module for builds that can do what is in the list.
    pub(crate) fn compile(&self, can: &List, who: &str) -> Result<Compiled, Stuck> {
        let mut prefixes = BTreeMap::new();
        let mut extensions = BTreeMap::new();
        for (&id, &file) in &self.doers {
            let decl = &self.typed.decls[id];
            let DeclKind::Effect { calls, .. } = &decl.kind else {
                continue;
            };
            if self.typed.files[decl.file].from != From::Plugin {
                continue;
            }
            for (at, call) in calls.iter().enumerate() {
                let EffectKind::Call { inputs, told, .. } = &call.kind else {
                    continue;
                };
                let feature = Feature {
                    kind: if *told { Kind::Tell } else { Kind::Effect },
                    name: self.typed.effect_name(id, at),
                };
                let Some(old) = can.features.get(&feature) else {
                    continue;
                };
                let n = old.inputs.len();
                if n >= inputs.len() || opens(inputs) || self.typed.answer_of(id, at).is_some() {
                    continue;
                }
                let mut one = List::default();
                add_prefix(&mut one, self.typed, id, at, n);
                if lacks(can, &one).is_empty()
                    && inputs[n..]
                        .iter()
                        .all(|i| i.has_default && at_default(self.typed, i, None))
                {
                    extensions.insert(feature.clone(), self.app.files[file].name.clone());
                    prefixes.insert((id, at), (n, inputs, feature));
                }
            }
        }
        let guarded = RefCell::new(BTreeSet::new());
        let blocked = RefCell::new(BTreeMap::new());
        let failed = RefCell::new(BTreeMap::new());
        let prefix = |id, at, call: &Call, place: Spot| {
            let key = (id, at);
            let Some(&(n, inputs, _)) = prefixes.get(&key) else {
                return usize::MAX;
            };
            if blocked.borrow().contains_key(&key) {
                return usize::MAX;
            }
            for (i, input) in inputs.iter().enumerate().skip(n) {
                if !at_default(
                    self.typed,
                    input,
                    call.inputs.get(i).and_then(Option::as_ref),
                ) {
                    failed
                        .borrow_mut()
                        .entry(key)
                        .or_insert((input.name.clone(), place));
                    break;
                }
            }
            n
        };
        let count = |id, at| {
            prefixes
                .get(&(id, at))
                .filter(|_| !blocked.borrow().contains_key(&(id, at)))
                .map_or(usize::MAX, |p| p.0)
        };
        let phones = phones(self.typed).0;
        let available = |of: Id, part: usize| {
            let mut one = List::default();
            for phone in phones.iter().filter(|it| it.decl == of) {
                add_phone(&mut one, self.typed, phone);
            }
            add_prefix(&mut one, self.typed, of, part, count(of, part));
            self.typed.answer_of(of, part).is_some()
                || lacks(can, &one).is_empty()
                || native::never_comes(self.typed, of, part)
        };
        let has = |id, at| !guarded.borrow().contains(&(id, at)) && available(id, at);
        let can_air = can.features.contains_key(&Feature {
            kind: Kind::Engine,
            name: Can::AirAssets.key(),
        });
        let has_asset = |path: &str| {
            can.features.contains_key(&Feature {
                kind: Kind::Asset,
                name: path.into(),
            }) || (can_air && self.air_files.contains_key(path))
        };
        let has_cap = |cap: &str| {
            let has = |name: &str| {
                can.features.contains_key(&Feature {
                    kind: Kind::Engine,
                    name: name.into(),
                })
            };
            match GUARDS.iter().find(|it| it.0 == cap) {
                Some((_, needs)) => needs.iter().all(|it| has(it)),
                None => cap.starts_with("look.") && has(&cap.replacen('.', " ", 1)),
            }
        };
        let shown = self.app.shown();
        let errors = |errors: &[drip_compiler::Error]| {
            let all = errors.iter().map(|error| error.show_in(&shown));
            let parts = errors.iter().map(|it| (Some(it.file), it.message.clone()));
            Stuck {
                why: all.collect::<Vec<_>>().join("\n"),
                parts: parts.collect(),
            }
        };
        let built = loop {
            let built = build_for_prefixes(
                self.typed,
                &[self.main],
                &has,
                &has_asset,
                &has_cap,
                &prefix,
            );
            // First take the fallback of has. A call left there can still use the short form.
            // Each retry disables a guard or commits a whole part to its full signature.
            if !failed.borrow().is_empty() {
                for (part, reason) in std::mem::take(&mut *failed.borrow_mut()) {
                    if !guarded.borrow_mut().insert(part) {
                        blocked.borrow_mut().insert(part, reason);
                    }
                }
                continue;
            }
            break built.map_err(|all| errors(&all))?;
        };
        for run in &built.runs {
            run.func.as_ref().map_err(|all| errors(all))?;
        }
        let nobody = native::unanswered(self.app, self.typed, &built);
        if !nobody.is_empty() {
            return Err(nobody.join("\n").into());
        }
        let mut list = List::default();
        let mut spots: BTreeMap<Feature, usize> = BTreeMap::new();
        let mut lack_notes: BTreeMap<Feature, String> = BTreeMap::new();
        let spot_at = |spot: Spot| -> String {
            shown
                .get(spot.file)
                .map(|&(file, text)| {
                    let (line, col) = place(text, spot.span.start);
                    format!(" ({file}:{line}:{col})")
                })
                .unwrap_or_default()
        };
        add_own(&mut list, Kind::Code, drip_code::FORMAT.to_string());
        lack_notes.insert(
            Feature {
                kind: Kind::Code,
                name: drip_code::FORMAT.to_string(),
            },
            "a newer module format is missing; ship a new app for the store to use it".into(),
        );
        for (it, spot) in built.engine_needs() {
            add_can(&mut list, &it);
            let fix = match guard_of(&it) {
                Some(guard) => format!(
                    "wrap it in `if has {guard} {{ .. }} else {{ .. }}` or ship a new app for the store"
                ),
                None => "ship a new app for the store to use it".into(),
            };
            let feature = Feature {
                kind: Kind::Engine,
                name: it.key(),
            };
            if let Some(spot) = spot {
                spots.insert(feature.clone(), spot.file);
            }
            let spot = spot.map_or(String::new(), spot_at);
            lack_notes.insert(feature, format!("{it} is missing{spot}; {fix}"));
        }
        let (mut uses, mut lost, mut parts) = (vec![], vec![], vec![]);
        for ask in built.asks() {
            let Some(part) = ask.of else {
                continue;
            };
            if let Some((input, place)) = blocked.borrow().get(&part) {
                let name = native::shown_part(self.typed, part.0, part.1);
                lack_notes.insert(
                    prefixes[&part].2.clone(),
                    format!("`{input}` of `{name}` needs a new app{}", spot_at(*place)),
                );
                spots.insert(prefixes[&part].2.clone(), place.file);
            } else if !available(part.0, part.1) {
                let (why, fix) = self.lacks(part, who);
                lost.push(self.with_fix(ask.place, &why, &fix));
                parts.push((Some(ask.place.file), why + &spot_at(ask.place)));
                continue;
            }
            list.hosts.extend(ask.hosts);
            uses.push((part, ask.place));
        }
        for (part, place) in built.screen_needs() {
            if !available(part.0, part.1) && !blocked.borrow().contains_key(&part) {
                let (why, fix) = self.lacks(part, who);
                lost.push(self.with_fix(place, &why, &fix));
                parts.push((Some(place.file), why + &spot_at(place)));
                continue;
            }
            uses.push((part, place));
        }
        let mut all = vec![];
        for (view, place) in built.phones() {
            let mut one = List::default();
            let shown = phones.iter().find(|it| phone_name(self.typed, it) == view);
            let shown = shown.expect("the build found it there");
            add_phone(&mut one, self.typed, shown);
            if let Some(lack) = lacks(can, &one).first() {
                let why = match lack {
                    Lack::Changed(_) => {
                        format!("The native view `{view}` in {who} of the app gets other inputs")
                    }
                    _ => format!("The native view `{view}` isn't in {who} of the app"),
                };
                let fix = format!(
                    "write `if has` with the view that shows it around that view. When nobody uses {who} any more, take it out of `release/builds`"
                );
                lost.push(self.with_fix(place, &why, &fix));
                parts.push((Some(place.file), why + &spot_at(place)));
            }
            add_phone(&mut list, self.typed, shown);
            all.push((Needs::View(view.into()), view.into(), place));
        }
        if !lost.is_empty() {
            lost.dedup();
            return Err(Stuck {
                why: lost.join("\n"),
                parts,
            });
        }
        uses.extend(built.events());
        for ((effect, part), place) in uses {
            add_prefix(&mut list, self.typed, effect, part, count(effect, part));
            all.push((
                Needs::Part(effect, part),
                native::shown_part(self.typed, effect, part),
                place,
            ));
        }
        // The module does these itself, so they are nothing that the app build has to have. Their permissions are.
        for ((effect, part), place) in built.answered() {
            let name = native::shown_part(self.typed, effect, part);
            all.push((Needs::Part(effect, part), name, place));
        }
        let mut needs = vec![];
        for (what, name, place) in all {
            for permission in self.permissions.get(&what).into_iter().flatten() {
                // Phones look for the very same words in the list of their build, which can have it for more versions of Android.
                let same = can.permissions.iter().find(|it| covers(it, permission));
                list.permissions.insert(same.unwrap_or(permission).clone());
                let (name, permission) = (name.clone(), permission.clone());
                needs.push(Use {
                    name,
                    permission,
                    place,
                });
            }
        }
        list.exports.clone_from(&self.typed.exports);
        if let Some(android @ needs::Android { names, .. }) = &self.names {
            // One with interfaces besides is used when all of its names are.
            let says = |it: &str| built.module.texts.iter().any(|text| **text == *it);
            for class in android.classes().filter(|it| it.split(AND).all(says)) {
                let feature = Feature {
                    kind: Kind::Extends,
                    name: class.clone(),
                };
                if !can.features.contains_key(&feature) {
                    let why = format!("its APK has no class that extends `{class}`");
                    lack_notes.insert(feature, why);
                }
                add_own(&mut list, Kind::Extends, class.clone());
            }
            for text in &built.module.texts {
                let Some(class) = class_in(text) else {
                    continue;
                };
                if names.never.iter().any(|it| holds(it, class)) {
                    let why = format!(
                        "`{text}`: no script may use `{class}`, because it leads around what the app allows"
                    );
                    return Err(Stuck {
                        parts: self.naming(class, &why),
                        why,
                    });
                }
                if names.always.iter().any(|it| holds(it, class)) {
                    continue;
                }
                let mut allowed = can.features.keys().filter(|it| it.kind == Kind::Android);
                let allowed = allowed.find(|it| it.name == "all" || holds(&it.name, class));
                let name = allowed.map_or_else(|| class.to_string(), |it| it.name.clone());
                if allowed.is_none() {
                    let feature = Feature {
                        kind: Kind::Android,
                        name: name.clone(),
                    };
                    lack_notes.insert(feature, format!("the app doesn't allow `{class}`"));
                }
                add_own(&mut list, Kind::Android, name);
            }
        }
        let mut named_assets = vec![];
        let mut air_bytes: BTreeMap<Name, Vec<u8>> = BTreeMap::new();
        let mut dynamic_picture = false;
        for used in built.assets() {
            match used.name {
                Some(raw) => {
                    let path = used.kind.path(&raw);
                    if used.kind == AssetKind::Picture
                        && let Some((asset, bytes)) = self.air_files.get(&path)
                    {
                        if can_air {
                            list.air_assets.insert(path.clone(), *asset);
                            air_bytes.insert(asset.name, bytes.clone());
                            add_can(&mut list, &Can::AirAssets);
                        } else if can.features.contains_key(&Feature {
                            kind: Kind::Asset,
                            name: path.clone(),
                        }) {
                            // Older build without `air_assets` already bundles this file inside its APK.
                            add_own(&mut list, Kind::Asset, path.clone());
                        } else {
                            add_can(&mut list, &Can::AirAssets);
                            let feature = Feature {
                                kind: Kind::Engine,
                                name: Can::AirAssets.key(),
                            };
                            spots.entry(feature.clone()).or_insert(used.place.file);
                            lack_notes
                                .entry(feature)
                                .or_insert_with(|| {
                                    let (file, text) = shown[used.place.file];
                                    let (line, col) = place(text, used.place.span.start);
                                    format!(
                                        "pictures over the air is missing ({file}:{line}:{col})\n    Fix: write `if {} {{ .. }} else {{ .. }}` around it or ship a new app for the store",
                                        used.kind.has_example(&raw)
                                    )
                                });
                        }
                    } else {
                        add_own(&mut list, Kind::Asset, path.clone());
                        let feature = Feature {
                            kind: Kind::Asset,
                            name: path.clone(),
                        };
                        spots.entry(feature.clone()).or_insert(used.place.file);
                        lack_notes
                            .entry(feature)
                            .or_insert_with(|| {
                                let (file, text) = shown[used.place.file];
                                let (line, col) = place(text, used.place.span.start);
                                format!(
                                    "the file {path} is missing ({file}:{line}:{col})\n    Fix: write `if {} {{ .. }} else {{ .. }}` around it",
                                    used.kind.has_example(&raw)
                                )
                            });
                    }
                    named_assets.push((used.kind, raw, used.place));
                }
                None => {
                    if used.kind == AssetKind::Picture {
                        dynamic_picture = true;
                    }
                    let kind = used.kind.label();
                    let example = match used.kind {
                        AssetKind::Font => "font(\"Inter\", 16)",
                        AssetKind::Picture => "picture(\"logo.png\")",
                        AssetKind::Sound => "Sounds.play(\"tick\")",
                        AssetKind::Icon => "icon(\"bell\")",
                    };
                    let why = format!(
                        "Warning: the {kind} name is worked out while the app runs, so `drip release` can't tell which builds have it"
                    );
                    let fix = format!(
                        "write the name as text, such as `{example}`, or guard it with `if has {kind}(\"..\")`"
                    );
                    self.asset_warnings
                        .borrow_mut()
                        .insert(format!("{}\n", self.with_fix(used.place, &why, &fix)));
                }
            }
        }
        if dynamic_picture && can_air && !self.air_files.is_empty() {
            for (path, (asset, bytes)) in &self.air_files {
                list.air_assets.insert(path.clone(), *asset);
                air_bytes.insert(asset.name, bytes.clone());
            }
            add_can(&mut list, &Can::AirAssets);
        }
        let saved = built.saved();
        add_saved(&mut list, self.typed, &saved);
        let olds = saved.iter();
        let olds = olds.flat_map(|it| saved_names(self.typed, it.id).split_off(1));
        list.gone.extend(olds);
        let module = encode(&built.module);
        let lines = built.lines(&shown).encode();
        self.lines.borrow_mut().insert(sha256(&module), lines);
        let modules = vec![module];
        Ok(Compiled {
            made: Made {
                extensions,
                list,
                modules,
                air_assets: air_bytes,
                lack_notes,
                part: None,
            },
            needs,
            assets: named_assets,
            spots,
        })
    }

    /// What this build lacks for these scripts, or nothing when it can run them.
    pub(crate) fn stuck(&self, can: &List, it: &Compiled) -> Option<Stuck> {
        let mut parts = vec![];
        for lack in lacks(can, &it.made.list) {
            match &lack {
                Lack::Permission(permission) => {
                    let why = lack.to_string();
                    let needs = it.needs.iter();
                    let mut needs = needs.filter(|it| it.permission == *permission).peekable();
                    if needs.peek().is_none() {
                        parts.push((None, why.clone()));
                    }
                    parts.extend(needs.map(|it| (Some(it.place.file), why.clone())));
                }
                Lack::Missing(feature) | Lack::Changed(feature) => {
                    let why = it.made.lack_notes.get(feature);
                    let why = why.map_or_else(|| lack.to_string(), |it| it.clone());
                    let why = why.lines().next().unwrap_or_default().to_string();
                    match it.spots.get(feature) {
                        Some(&file) => parts.push((Some(file), why)),
                        None => parts.extend(self.naming(&feature.name, &why)),
                    }
                }
            }
        }
        let why = parts.iter().map(|it| &*it.1).collect::<Vec<_>>().join("\n");
        (!parts.is_empty()).then_some(Stuck { why, parts })
    }

    /// This reason for each file with this word in it. A text with a class of Android has no other place.
    fn naming(&self, word: &str, why: &str) -> Vec<(Option<usize>, String)> {
        let files = self.app.files.iter().enumerate();
        let all = files.filter(|(_, file)| file.text.contains(word));
        let mut all: Vec<_> = all.map(|(at, _)| (Some(at), why.to_string())).collect();
        if all.is_empty() {
            all.push((None, why.to_string()));
        }
        all
    }

    pub(crate) fn asset_warnings(&self) -> String {
        self.asset_warnings.borrow().iter().cloned().collect()
    }

    /// What is wrong with using this in a build without it, and what helps.
    fn lacks(&self, (effect, part): (Id, usize), who: &str) -> (String, String) {
        let name = native::shown_part(self.typed, effect, part);
        let why = format!("`{name}` isn't in {who} of the app");
        let fix = format!(
            "write `if has {name} {{ .. }} else {{ .. }}` around it. When nobody uses {who} any more, take it out of `release/builds`"
        );
        (why, fix)
    }

    fn with_fix(&self, place: Spot, why: &str, fix: &str) -> String {
        let shown = show_place(&self.app.shown(), place.file, place.span, why);
        format!("{}\n  Fix: {fix}", shown.trim_end())
    }

    /// Reuses the module compiled during `permissions()` when `can` has the same capabilities.
    pub(crate) fn take_cached(&self, can: &List) -> Option<Made> {
        let mut cached = self.cached.borrow_mut();
        if cached
            .as_ref()
            .is_some_and(|(key, _)| *key == can.short_name())
        {
            cached.take().map(|(_, made)| made)
        } else {
            None
        }
    }

    /// Compares what the scripts need with the finished manifest and the app's bundled files.
    pub(crate) fn permissions(&self, now: &List, manifest: &Manifest) -> Result<String> {
        let compiled = self.compile(now, "the new build");
        let compiled = compiled.map_err(|it| one(it.why))?;
        let uses_air_assets = !compiled.made.list.air_assets.is_empty();
        let android = compiled.made.list.features.keys();
        let android = android.filter(|it| it.kind == Kind::Android);
        let android: Vec<String> = android.map(|it| it.name.clone()).collect();
        *self.cached.borrow_mut() = Some((now.short_name(), compiled.made));
        let (needs, named_assets) = (compiled.needs, compiled.assets);
        let mut missing: BTreeMap<String, String> = BTreeMap::new();
        for (kind, raw, place) in named_assets {
            let path = kind.path(&raw);
            let present = now.features.contains_key(&Feature {
                kind: Kind::Asset,
                name: path.clone(),
            }) || self.air_files.contains_key(&path);
            if !present {
                missing.entry(format!("asset:{path}")).or_insert_with(|| {
                    let why = format!("`{path}` isn't in the app's folder");
                    let fix = assets::fix(&self.app.folder, &path);
                    self.with_fix(place, &why, &fix)
                });
            }
        }
        if let Some(names) = &self.names {
            // A name that is put together of parts that the compiler knows. The files say the others already.
            let lacks = android.iter().filter(|it| !names.allowed.contains(it));
            let shown: Vec<String> = lacks.map(|it| format!("`{it}`")).collect();
            if !shown.is_empty() {
                let why = format!(
                    "The scripts use {}, and no file says so\n  Fix: write each name as a whole, with `needs` for it at the top of the file",
                    shown.join(", ")
                );
                missing.insert("android".into(), why);
            }
        }
        for need in &needs {
            let (name, permission) = (&need.name, &*need.permission);
            if !manifest.has(permission) {
                missing.entry(format!("perm:{permission}")).or_insert_with(|| {
                    let why = format!(
                        "`{name}` needs the permission {permission}, and the app doesn't have it"
                    );
                    let fix = format!(
                        "add this line to AndroidManifest.xml: {}",
                        line_for(permission)
                    );
                    self.with_fix(need.place, &why, &fix)
                });
            }
        }
        if !missing.is_empty() {
            return Err(missing.into_values().collect());
        }
        let used: BTreeSet<&String> = needs.iter().map(|need| &need.permission).collect();
        let idle = manifest.permissions.iter();
        let idle = idle.filter(|it| {
            let known = used.iter().any(|need| covers(it, need)) || manifest.own.contains(*it);
            !known
                && !self.brought.contains(*it)
                && *it != FOR_UPDATES
                && !(uses_air_assets && *it == FOR_NETWORK_STATE)
        });
        let idle = idle.map(|it| {
            format!(
                "Warning: the app has the permission {it}, and nothing in its scripts uses it. The store will ask why\n  \
                 Fix: take this line out of AndroidManifest.xml: {}\n",
                line_for(it)
            )
        });
        let mut all: String = idle.collect();
        for it in &self.later {
            all += &format!(
                "Warning: AndroidManifest.xml has no {it}, so phones get it only with the next app from the store\n  \
                 Fix: for that one, let `drip native` write the manifest again\n"
            );
        }
        if !manifest.permissions.contains(FOR_UPDATES) {
            all += &format!(
                "Warning: the app doesn't have the permission {FOR_UPDATES}, so its phones never get an update over the air\n  \
                 Fix: add this line to AndroidManifest.xml: {}\n",
                line_for(FOR_UPDATES)
            );
        }
        if uses_air_assets && !manifest.permissions.contains(FOR_NETWORK_STATE) {
            all += &format!(
                "Warning: the app has `release/air_assets` without the permission {FOR_NETWORK_STATE}, so background picture downloads won't run on Wi-Fi\n  \
                 Fix: add this line to AndroidManifest.xml: {}\n",
                line_for(FOR_NETWORK_STATE)
            );
        }
        Ok(all)
    }
}

/// What `drip native` writes into the native code of this app.
pub fn mark(app: &app::App, typed: &App) -> Result<String> {
    // Whether a plugin runs on the app's oldest Android is for the release to say.
    let manifest = Manifest {
        oldest: u32::MAX,
        ..Manifest::default()
    };
    let scripts = Scripts::new(app, typed, &manifest)?;
    Ok(drip_release::mark(
        &scripts.build(&manifest, Key::default())?,
    ))
}

/// What earlier releases left in the folder `release`.
pub struct Kept {
    folder: PathBuf,
    pub builds: Vec<Build>,
    pub sent: Vec<List>,
    pub history: History,
    /// The saved values that may be lost, which the developer wrote down.
    pub(crate) gone: BTreeSet<String>,
}

impl Kept {
    /// What phones may have saved, with the names that every release so far has used.
    pub fn saved(&self) -> Vec<String> {
        let builds = self.builds.iter().map(|it| &it.app.list);
        let all = builds.chain(&self.sent).flat_map(|it| it.saved.keys());
        all.cloned().collect()
    }

    pub fn read(folder: &Path) -> Result<Self> {
        let list = |path: &Path| {
            let list = List::decode(&read(path)?);
            list.map_err(|why| one(format!("{}: {why}", path.display())))
        };
        let lists = |name: &str| -> Result<Vec<PathBuf>> {
            let folder = folder.join(name);
            let all = if folder.is_dir() {
                native::files_in(&folder).map_err(one)?
            } else {
                vec![]
            };
            let all = all.into_iter();
            Ok(all
                .filter(|it| it.extension().is_some_and(|it| it == "list"))
                .collect())
        };
        let mut builds = vec![];
        for path in lists("builds")? {
            let wrong = |path: &Path| {
                one(format!(
                    "{} isn't what `drip release` wrote",
                    path.display()
                ))
            };
            let number = path
                .file_stem()
                .and_then(|name| name.to_str()?.parse().ok());
            let native_path = path.with_extension("native");
            let native = String::from_utf8_lossy(&read(&native_path)?).into_owned();
            let native = native.lines().map(|line| {
                let (name, contents) = line.rsplit_once(' ')?;
                Some((name.to_string(), Name::read(contents)?))
            });
            let inside_path = path.with_extension("inside");
            let insides = if inside_path.exists() {
                read_insides(&inside_path)?
            } else {
                vec![]
            };
            builds.push(Build {
                number: number.ok_or_else(|| wrong(&path))?,
                app: drip_release::App {
                    list: list(&path)?,
                    native: native
                        .collect::<Option<_>>()
                        .ok_or_else(|| wrong(&native_path))?,
                },
                insides,
            });
        }
        let sent = lists("sent")?;
        let sent = sent.iter().map(|path| list(path));
        let sent: Vec<List> = sent.collect::<Result<_>>()?;
        let mut notes = BTreeMap::new();
        for list in &sent {
            if let Entry::Vacant(new) = notes.entry(list.number) {
                new.insert(read_note(folder, list.number)?);
            }
        }
        let gone = folder.join("gone");
        let gone = if gone.exists() { read(&gone)? } else { vec![] };
        let gone = String::from_utf8_lossy(&gone);
        let gone = gone.lines().map(|line| line.trim().to_string());
        Ok(Kept {
            folder: folder.into(),
            builds,
            sent,
            history: History::new(notes),
            gone: gone.collect(),
        })
    }

    /// What `release/restore` says: the saved values that phones put back, each with the first and the last release that saved it wrongly.
    pub fn restore(&self) -> Result<BTreeMap<String, (u64, u64)>> {
        let path = self.folder.join("restore");
        let text = if path.exists() { read(&path)? } else { vec![] };
        let lists = self.builds.iter().map(|it| &it.app.list);
        let last = lists.chain(&self.sent).map(|it| it.number).max();
        let last = last.unwrap_or(0);
        let known: BTreeSet<String> = self.saved().into_iter().collect();
        let mut all = BTreeMap::new();
        for (at, line) in String::from_utf8_lossy(&text).lines().enumerate() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let wrong = |why: String| one(format!("{}, line {}: {why}", path.display(), at + 1));
            let read = |(name, releases): (&str, &str)| {
                let (from, to) = releases.split_once('-').unwrap_or((releases, releases));
                let from: u64 = from.parse().ok().filter(|it| *it > 0)?;
                let to = to.parse().ok().filter(|to| from <= *to)?;
                Some((name.trim_end().to_string(), (from, to)))
            };
            let (name, releases) = line.rsplit_once(' ').and_then(read).ok_or_else(|| {
                wrong(format!(
                    "`{line}` isn't a saved value and the releases that got it wrong, such as `app.cart 9` or `app.cart 9-10`"
                ))
            })?;
            if releases.1 > last {
                let to = releases.1;
                return Err(wrong(format!("there is no release {to} yet")));
            }
            if !known.contains(&name) {
                return Err(wrong(format!("no release so far saved `{name}`")));
            }
            if all.insert(name.clone(), releases).is_some() {
                return Err(wrong(format!(
                    "`{name}` is there twice\n  Fix: write one line, from the first bad release to the last one"
                )));
            }
        }
        Ok(all)
    }

    /// The names of `saved` values that others started with: each of those with its first release. A module that isn't here any more says
    /// nothing.
    pub fn moved(&self) -> BTreeMap<String, BTreeMap<String, u64>> {
        let mut all = BTreeMap::<String, BTreeMap<String, u64>>::new();
        // A build list and its matching sent list reference the same module hash; decode and check each once.
        let mut seen: HashMap<Name, Vec<(String, String)>> = HashMap::new();
        let builds = self.builds.iter().map(|build| &build.app.list);
        let lists: Vec<&List> = builds.chain(&self.sent).collect();
        // A build that got only a part of a release can have just the old name there, and in later ones.
        let last_without = |old: &String, new: &String| {
            let own = |it: &&&List| it.saved.contains_key(old) && !it.gone.contains(old);
            let history = &self.history;
            let all = lists.iter().filter(own);
            let all = all.filter(|it| !it.saved.contains_key(new));
            let all = all.map(|it| it.number);
            all.filter(|it| !history.went_back(*it) && !history.is_refresh(*it))
                .max()
        };
        for &list in &lists {
            for file in &list.files {
                let pairs = seen.entry(file.name).or_insert_with(|| {
                    let bytes = self.module(file.name);
                    let Some(module) = bytes.and_then(|it| check(decode(&it).ok()?).ok()) else {
                        return vec![];
                    };
                    let mut pairs = vec![];
                    for (at, state) in module.states.iter().enumerate() {
                        if state.saved.is_none() {
                            continue;
                        }
                        let mut names = names_in(&module, at).into_iter();
                        let new = names.next().expect("it has a name now");
                        let from = module.starts_with(at).into_iter();
                        let from = from.map(|old| names_in(&module, old).swap_remove(0));
                        for old in from.chain(names) {
                            pairs.push((old, new.clone()));
                        }
                    }
                    pairs
                });
                for (old, new) in pairs {
                    if last_without(old, new).is_some_and(|it| it >= list.number) {
                        continue;
                    }
                    let since = all.entry(old.clone()).or_default().entry(new.clone());
                    let since = since.or_insert(list.number);
                    *since = list.number.min(*since);
                }
            }
        }
        all
    }

    /// The module with this name, from what is for the server or else for the app. A damaged one is only given when no other is there.
    pub fn module(&self, name: Name) -> Option<Vec<u8>> {
        let path = file_path(name);
        let all = ["server", "app"].map(|of| fs::read(self.folder.join(of).join(&path)).ok());
        let mut all: Vec<Vec<u8>> = all.into_iter().flatten().collect();
        let good = all.iter().position(|it| sha256(it) == name);
        (!all.is_empty()).then(|| all.swap_remove(good.unwrap_or(0)))
    }

    /// What can take phones back from the releases of `plan`. `refresh_of` is the release that this one refreshes.
    pub fn ways_back(
        &self,
        plan: &Plan,
        revert: Revert,
        refresh_of: Option<u64>,
        online: &Online,
    ) -> WaysBack {
        if revert == Revert::None {
            return WaysBack::new();
        }
        let before = Before {
            past: &self.sent,
            history: &self.history,
            moved: &self.moved(),
        };
        let leads = Leads {
            to_app: revert == Revert::App,
            refresh_of,
            taken_back: online.taken_back(),
        };
        ways_back(&self.builds, &before, plan, &leads, |name| {
            let missing = || {
                format!(
                    "A file of the release before it isn't here: {}",
                    file_path(name)
                )
            };
            self.module(name).ok_or_else(missing)
        })
    }

    /// The signed way back from the release with this list, if one was signed.
    pub fn way_back(&self, list: &List) -> Result<Option<Vec<u8>>> {
        let path = back_in(&self.folder, list);
        if path.exists() {
            read(&path).map(Some)
        } else {
            Ok(None)
        }
    }

    /// The signed form of a list, when it's among the newest for the web server.
    pub fn signed(&self, list: &List, bytes: &[u8]) -> Result<Option<Vec<u8>>> {
        let folder = match self.history.preview_of(list.number) {
            Some(slug) => self
                .folder
                .join("server/preview")
                .join(slug)
                .join(&list.made_for),
            None => self.folder.join("server").join(&list.made_for),
        };
        if !folder.is_dir() {
            return Ok(None);
        }
        let mut found = None;
        for path in native::files_in(&folder).map_err(one)? {
            let signed = read(&path)?;
            if signed.ends_with(bytes) && signed.len() <= 4 + MAX_SIGNATURE + bytes.len() {
                found = Some(signed);
            }
        }
        Ok(found)
    }

    /// What `drip release` wrote about the native halves of a build.
    pub fn native(&self, build: &Build) -> Result<Vec<u8>> {
        let name = format!("{}.native", build.number);
        read(&self.folder.join("builds").join(name))
    }

    /// The exact bytes on disk for a sent list (preserving `DREL` v1 lists from earlier releases).
    pub fn sent_bytes(&self, list: &List) -> Result<Vec<u8>> {
        let path = self
            .folder
            .join("sent")
            .join(format!("{}-{}.list", list.number, list.made_for));
        if path.exists() {
            read(&path)
        } else {
            list.encode().map_err(|why| one(why.into()))
        }
    }

    /// The exact bytes on disk for a build list (preserving `DREL` v1 builds).
    pub fn build_bytes(&self, build: &Build) -> Result<Vec<u8>> {
        let path = self
            .folder
            .join("builds")
            .join(format!("{}.list", build.number));
        if path.exists() {
            read(&path)
        } else {
            build.app.list.encode().map_err(|why| one(why.into()))
        }
    }

    /// Puts the folder of a new app build in the place of `app`.
    pub fn replace_app(&self, new: &Path) -> Result<()> {
        let inside = self.folder.join("app");
        if inside.exists() {
            self.keep_modules()?;
            fs::remove_dir_all(&inside).map_err(|error| at(&inside, error))?;
        }
        fs::rename(new, &inside).map_err(|error| at(&inside, error))
    }

    /// The next app build takes the place of the one in `app`. Its modules go to those for the server, or nobody could go back to them.
    fn keep_modules(&self) -> Result<()> {
        let server = self.folder.join("server");
        for path in native::files_in(&self.folder.join("app/files")).map_err(one)? {
            let Some(name) = path.file_name() else {
                continue;
            };
            let to = server.join("files").join(name);
            let bytes = read(&path)?;
            if !to.exists() {
                write(&to, &bytes)?;
            }
            if let Some(hash) = name.to_str().and_then(Name::read) {
                let gz = server.join(packed_file_path(hash));
                if !gz.exists() {
                    write_packed(&server, hash, &bytes)?;
                }
            }
        }
        Ok(())
    }

    /// Where the lines of the instructions of a release are.
    pub fn lines_of(&self, list: &List) -> PathBuf {
        lines_in(&self.folder, list)
    }

    /// The key that signs, with its turn. For a try without one it's as if it was still that of the last release.
    pub fn key_for(&self, keys: &Keys, file: &str, second: bool, tries: bool) -> Result<Key> {
        if !tries && !keys.can_sign_first() {
            return Err(one(no_key(file)));
        }
        if let Some(public) = keys.first_public_without_prompt().map_err(one)? {
            return self.key(public, second);
        }
        if keys.can_sign_first() {
            if !second && let Some(last) = self.last_key() {
                return Ok(last.clone());
            }
            if !tries {
                return self.key(keys.first_public().map_err(one)?, second);
            }
        }
        if !tries {
            return Err(one(no_key(file)));
        }
        // Before the first release any will do, because no phone ever sees it.
        Ok(self.last_key().cloned().unwrap_or(Key {
            turn: 0,
            public: vec![0],
        }))
    }

    /// The noted version of a release, or computed from `build` when `.about` has none.
    fn version_of(&self, build: &Build, number: u64) -> String {
        let noted = self.history.version(number);
        if noted.contains('.') {
            noted.to_string()
        } else {
            version(build, number)
        }
    }

    /// The first key of the last release.
    pub fn last_key(&self) -> Option<&Key> {
        let builds = self.builds.iter().map(|build| &build.app.list);
        let all = builds.chain(&self.sent).map(|list| &list.key);
        all.max_by_key(|key| key.turn)
    }

    /// The first key with its turn, which goes up when the key isn't the one of the last release.
    fn key(&self, public: Vec<u8>, second: bool) -> Result<Key> {
        let Some(last) = self.last_key() else {
            return Ok(Key { turn: 0, public });
        };
        match (last.public == public, second) {
            (true, false) => Ok(last.clone()),
            (false, true) => Ok(Key {
                turn: last.turn + 1,
                public,
            }),
            (true, true) => Err(one(
                "The phones know the first key already, so the second one isn't needed. Take it away again".into(),
            )),
            (false, false) => Err(one(
                "The first key in `.keys` is another one than that of the last release, and the phones only take it when the second \
                 key signs this release. Give its file too: `drip release app.drip AndroidManifest.xml second.pem`"
                    .into(),
            )),
        }
    }
}

/// Writes what the web server needs, and says so. The folder is `release`, or where a release waits until the server has it.
pub fn serve(
    folder: &Path,
    releases: &[&Release],
    signed: &[Signed],
    turns: Range<u32>,
) -> Result<String> {
    let server = folder.join("server");
    for release in releases {
        write_modules(&server, release)?;
        for (name, bytes) in &release.modules {
            write_packed(&server, *name, bytes)?;
        }
        write_air_assets(&server, release)?;
    }
    for release in signed {
        for turn in turns.clone() {
            let path = server.join(list_path(&release.short_name, turn));
            write(&path, &release.bytes)?;
        }
    }
    if signed.is_empty() {
        return Ok(String::new());
    }
    if releases
        .iter()
        .all(|it| it.list.to_app && it.air_assets.is_empty())
    {
        return Ok(format!("{} is for the web server\n", server.display()));
    }
    Ok(format!(
        "{} is for the web server. Copy its folder `files` before the rest\n",
        server.display()
    ))
}

/// Writes what a preview release needs in `waiting/server/files` and
/// `waiting/server/preview/<slug>/<short>/<turn>.list`, never touching `main`'s `.list`.
pub fn serve_preview(
    folder: &Path,
    slug: &str,
    releases: &[&Release],
    signed: &[Signed],
    turns: Range<u32>,
) -> Result<()> {
    let server = folder.join("server");
    for release in releases {
        write_modules(&server, release)?;
        write_air_assets(&server, release)?;
    }
    let preview_dir = server.join("preview").join(slug);
    for release in signed {
        for turn in turns.clone() {
            let path = preview_dir.join(list_path(&release.short_name, turn));
            write(&path, &release.bytes)?;
        }
    }
    Ok(())
}

/// Notes what was sent. All of these have the same number. `lines` gives the lines of a release.
pub fn note(
    folder: &Path,
    sent: &Sent,
    releases: &[&Release],
    lines: impl Fn(&Release) -> Option<Vec<u8>>,
) -> Result<()> {
    debug_assert!(
        usize::from(sent.back_to.is_some())
            + usize::from(sent.preview.is_some())
            + usize::from(sent.refresh_of.is_some())
            <= 1
    );
    let mut text = format!("version {}\n", sent.version);
    if let Some(back) = sent.back_to {
        text += &format!("back to {back}\n");
    }
    if let Some(slug) = &sent.preview {
        text += &format!("preview {slug}\n");
    }
    if let Some(of) = sent.refresh_of {
        text += &format!("refresh of {of}\n");
    }
    // The lists come last, so that none is there without the rest.
    for release in releases {
        let about = folder.join(format!("sent/{}.about", release.list.number));
        write(&about, text.as_bytes())?;
        if let Some(lines) = lines(release) {
            write(&lines_in(folder, &release.list), &lines)?;
        }
    }
    for release in releases {
        let path = lines_in(folder, &release.list).with_extension("list");
        write(&path, &bytes_of(&release.list)?)?;
    }
    Ok(())
}

/// Keeps the signed ways back next to the lists of their release.
pub fn write_ways_back(folder: &Path, number: u64, signed: &[Signed]) -> Result<()> {
    for it in signed {
        let name = format!("{number}-{}.back", it.short_name);
        write(&folder.join("sent").join(name), &it.bytes)?;
    }
    Ok(())
}

/// Where the signed way back from the release with this list is, or from the list of the way back itself.
pub fn back_in(folder: &Path, list: &List) -> PathBuf {
    let name = format!("{}-{}.back", list.number, list.made_for);
    folder.join("sent").join(name)
}

fn lines_in(folder: &Path, list: &List) -> PathBuf {
    let name = format!("{}-{}.lines", list.number, list.made_for);
    folder.join("sent").join(name)
}

fn read_insides(path: &Path) -> Result<Vec<u64>> {
    let wrong = || {
        one(format!(
            "{} isn't what `drip release` wrote",
            path.display()
        ))
    };
    let text = String::from_utf8(read(path)?).map_err(|_| wrong())?;
    let mut out = Vec::new();
    for line in text.lines() {
        let number: u64 = line.parse().map_err(|_| wrong())?;
        if number == 0 || line != number.to_string() {
            return Err(wrong());
        }
        if out.last().is_some_and(|&prev| number <= prev) {
            return Err(wrong());
        }
        out.push(number);
    }
    Ok(out)
}

/// What `note` wrote about a release. The number has to do as the name of one without that.
fn read_note(folder: &Path, number: u64) -> Result<Sent> {
    let path = folder.join("sent").join(format!("{number}.about"));
    let mut sent = Sent {
        version: format!("release {number}"),
        back_to: None,
        preview: None,
        refresh_of: None,
    };
    if !path.exists() {
        return Ok(sent);
    }
    for line in String::from_utf8_lossy(&read(&path)?).lines() {
        if let Some(version) = line.strip_prefix("version ") {
            sent.version = version.into();
        } else if let Some(to) = line.strip_prefix("back to ").and_then(BackTo::read) {
            sent.back_to = Some(to);
        } else if let Some(slug) = line.strip_prefix("preview ").filter(|it| is_slug(it)) {
            sent.preview = Some(slug.into());
        } else if let Some(of) = line
            .strip_prefix("refresh of ")
            .and_then(|it| it.parse::<u64>().ok())
            .filter(|&it| it > 0 && it < number && sent.refresh_of.is_none())
        {
            sent.refresh_of = Some(of);
        } else {
            return Err(one(format!(
                "{}: `{line}` isn't what `drip release` wrote",
                path.display()
            )));
        }
    }
    let kinds = usize::from(sent.back_to.is_some())
        + usize::from(sent.preview.is_some())
        + usize::from(sent.refresh_of.is_some());
    if kinds > 1 {
        return Err(one(format!(
            "{}: a release can only have one of `back to`, `preview`, or `refresh of`",
            path.display()
        )));
    }
    Ok(sent)
}

pub fn no_key(file: &str) -> String {
    format!("There is no key to sign with. `drip keys {file}` makes it")
}

/// The names of a state as the list of a release has them, first the one that it has in this module.
fn names_in(module: &Checked, state: usize) -> Vec<String> {
    let names = |name: &str, of: Of| {
        let was = module.was.iter().filter(move |it| it.of == of);
        let was: Vec<String> = was.map(|it| it.name.clone()).collect();
        iter::once(name.to_string()).chain(was)
    };
    let own = &module.states[state];
    let mut scopes = vec![];
    let mut around = own.scope;
    while let Some(scope) = module.scope(around) {
        let keys = scope
            .key
            .iter()
            .map(|&key| match module.types[usize::from(key)] {
                Type::Text => "text",
                Type::Bool => "bool",
                _ => "int",
            });
        let keys: Vec<&str> = keys.collect();
        scopes.push((names(&scope.name, Of::Scope(around)), keys.join(", ")));
        around = scope.parent;
    }
    all_names(
        names(&own.name, Of::State(state as u32)),
        scopes.into_iter(),
    )
}

fn bytes_of(list: &List) -> Result<Vec<u8>> {
    list.encode().map_err(|why| one(format!("The list: {why}")))
}

fn write_modules(folder: &Path, release: &Release) -> Result<()> {
    let mut modules = release.modules.iter();
    modules.try_for_each(|(name, bytes)| write(&folder.join(file_path(*name)), bytes))
}

/// Writes pictures in `air_assets` plain under `files/<sha256>` (they are packed already, so no `.gz`).
fn write_air_assets(folder: &Path, release: &Release) -> Result<()> {
    let mut pictures = release.air_assets.iter();
    pictures.try_for_each(|(name, bytes)| write(&folder.join(file_path(*name)), bytes))
}

/// Writes `files/<sha256>.gz` beside the plain module when `gzip` makes it smaller.
/// If `gzip` is absent or does not shrink the module, leaves only the plain file.
fn write_packed(folder: &Path, name: Name, plain: &[u8]) -> Result<()> {
    if let Ok(Some(packed)) = drip_server_core::pack(plain) {
        write(&folder.join(packed_file_path(name)), &packed)?;
    }
    Ok(())
}

pub fn at(path: &Path, error: std::io::Error) -> Vec<String> {
    one(format!("{}: {error}", path.display()))
}

pub fn read(path: &Path) -> Result<Vec<u8>> {
    fs::read(path).map_err(|error| at(path, error))
}

pub fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    let folder = path.parent().unwrap_or(Path::new(""));
    let written = fs::create_dir_all(folder).and_then(|()| fs::write(path, bytes));
    written.map_err(|error| at(path, error))
}

/// Previous release's salted environment hashes, stored outside the reproducible build.
struct EnvSnapshot {
    number: u64,
    salt: Name,
    entries: BTreeMap<String, Option<Name>>,
}

fn read_prev_env(kept: &Kept) -> Result<Option<EnvSnapshot>> {
    let mut prev: Option<u64> = None;
    for list in &kept.sent {
        if kept.history.went_back(list.number)
            || kept.history.is_preview(list.number)
            || kept.history.is_refresh(list.number)
        {
            continue;
        }
        let path = kept.folder.join(format!("sent/{}.env", list.number));
        if path.exists() && prev.is_none_or(|n| list.number > n) {
            prev = Some(list.number);
        }
    }
    let Some(number) = prev else {
        return Ok(None);
    };
    let path = kept.folder.join(format!("sent/{number}.env"));
    let text = String::from_utf8_lossy(&read(&path)?).into_owned();
    let mut lines = text.lines();
    let salt = lines
        .next()
        .and_then(|line| line.strip_prefix("salt "))
        .and_then(Name::read)
        .ok_or_else(|| {
            one(format!(
                "{} isn't what `drip release` wrote",
                path.display()
            ))
        })?;
    let mut entries = BTreeMap::new();
    for line in lines {
        if line.is_empty() {
            continue;
        }
        let parts: Vec<&str> = line.split(' ').collect();
        match parts.as_slice() {
            [name, "missing"] => {
                entries.insert((*name).to_string(), None);
            }
            [name, "present", hex] => {
                let hash = Name::read(hex).ok_or_else(|| {
                    one(format!(
                        "{} isn't what `drip release` wrote",
                        path.display()
                    ))
                })?;
                entries.insert((*name).to_string(), Some(hash));
            }
            _ => {
                return Err(one(format!(
                    "{} isn't what `drip release` wrote",
                    path.display()
                )));
            }
        }
    }
    Ok(Some(EnvSnapshot {
        number,
        salt,
        entries,
    }))
}

fn check_env_changes(kept: &Kept, current: &[EnvEntry]) -> Result<(String, crate::diff::EnvDiff)> {
    let mut diff = crate::diff::EnvDiff::default();
    let Some(prev) = read_prev_env(kept)? else {
        for entry in current {
            if entry.is_present() {
                diff.added.push(entry.name.clone());
            }
        }
        return Ok((String::new(), diff));
    };
    let mut newly_missing = vec![];
    let mut changed = vec![];
    let mut seen_names = BTreeSet::new();
    for entry in current {
        seen_names.insert(entry.name.as_str());
        let prev_state = prev.entries.get(&entry.name);
        if matches!(prev_state, Some(Some(_))) && !entry.is_present() {
            newly_missing.push(format!(
                "Environment name `{}` was set in release {} and is missing now\n  Fix: set `{}` in the environment or `.env`",
                entry.name, prev.number, entry.name
            ));
            continue;
        }
        let now_hash = entry
            .fingerprint(&prev.salt.0, |bytes| sha256(bytes).0)
            .map(Name);
        match (prev_state, now_hash) {
            (Some(Some(old)), Some(now)) if *old != now => {
                changed.push(entry.name.clone());
                diff.changed.push(entry.name.clone());
            }
            (Some(None) | None, Some(_)) => {
                changed.push(entry.name.clone());
                diff.added.push(entry.name.clone());
            }
            _ => {}
        }
    }
    for old_name in prev.entries.keys() {
        if !seen_names.contains(old_name.as_str()) {
            diff.removed.push(old_name.clone());
        }
    }
    if !newly_missing.is_empty() {
        return Err(newly_missing);
    }
    if changed.is_empty() {
        return Ok((String::new(), diff));
    }
    let mut out = format!("Changed environment names since release {}:\n", prev.number);
    for name in changed {
        out += &format!("  {name}\n");
    }
    Ok((out, diff))
}

fn random_salt() -> Result<Name> {
    use std::io::Read;
    let mut bytes = [0u8; 32];
    let mut file = fs::File::open("/dev/urandom").map_err(|e| one(format!("/dev/urandom: {e}")))?;
    file.read_exact(&mut bytes)
        .map_err(|e| one(format!("/dev/urandom: {e}")))?;
    Ok(Name(bytes))
}

fn write_env_hashes(folder: &Path, number: u64, entries: &[EnvEntry]) -> Result<()> {
    let salt = random_salt()?;
    let mut out = format!("salt {salt}\n");
    for entry in entries {
        if let Some(hash) = entry
            .fingerprint(&salt.0, |bytes| sha256(bytes).0)
            .map(Name)
        {
            out += &format!("{} present {hash}\n", entry.name);
        } else {
            out += &format!("{} missing\n", entry.name);
        }
    }
    write(&folder.join(format!("sent/{number}.env")), out.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use drip_engine::release::File;

    #[test]
    fn list_inside_refuses_to_app_and_empty_files() {
        let can = List {
            app: "in.example".into(),
            number: 1,
            files: vec![File {
                name: sha256(b"m"),
                size: 1,
            }],
            ..List::default()
        };
        let to_app = List {
            number: 3,
            to_app: true,
            files: vec![],
            ..can.clone()
        };
        let err = list_inside(&can, &to_app).unwrap_err();
        assert!(err[0].contains("has no module of its own"), "{err:?}");

        let empty = List {
            number: 4,
            files: vec![],
            ..can.clone()
        };
        assert!(list_inside(&can, &empty).is_err());
        assert!(list_inside(&can, &can).is_ok());
    }

    #[test]
    fn read_insides_checks_order_and_duplicates() {
        let dir = std::env::temp_dir().join(format!("drip-insides-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("1.inside");

        fs::write(&path, "2\n5\n").unwrap();
        assert_eq!(read_insides(&path), Ok(vec![2, 5]));

        for bad in ["0\n", "5\n2\n", "2\n2\n", "02\n", "abc\n"] {
            fs::write(&path, bad).unwrap();
            assert!(read_insides(&path).is_err(), "{bad:?}");
        }
        let _ = fs::remove_dir_all(&dir);
    }
}
