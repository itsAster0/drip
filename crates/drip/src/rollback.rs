//! `drip rollback`: a new release with the code of an older one. drip-release decides what goes to whom, and what that does to saved
//! values. This names the releases, asks and keeps the files: "Going back" in `docs/release.md`.

use crate::channel;
use crate::cli;
use crate::paint;
use crate::release::{Asked, Kept, Result, folder_of, no_key, note, now, one, read, say, serve};
use crate::send::{self, make_waiting};
use drip_compiler::Lines;
use drip_engine::release::{List, file_path};
use drip_release::{
    About, Back, BackTo, Before, Keys, Manifest, Release, Sent, SignerConfig, Way, back,
    back_to_app, when,
};
use std::collections::BTreeSet;
use std::fs;
use std::io::{IsTerminal, stdin};
use std::path::{Path, PathBuf};

pub fn command(it: cli::Rollback) -> bool {
    paint::json_mode(it.json);
    let result = if it.rollout.is_given() {
        Err(one(
            "Going back is a repair and always goes to all phones at once".into(),
        ))
    } else {
        let asked = Asked::new(&it.doing, it.about, it.rollout).map(|mut asked| {
            asked.sign_cmd = it.sign.sign_cmd;
            asked
        });
        let (file, manifest) = (&it.app.app.file, Path::new(&it.app.manifest));
        asked.and_then(|asked| go_back(file, manifest, it.to.as_deref(), it.to_app, &asked))
    };
    if it.json {
        return match result {
            Ok(text) => {
                let json = crate::json::good(&[("sent", crate::json::sent_releases(&text))]);
                say(Ok(text));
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
    say(result)
}

/// The scripts aren't read, because a mistake in them mustn't keep anybody from going back.
fn go_back(
    file: &str,
    manifest_path: &Path,
    to: Option<&str>,
    to_app: bool,
    asked: &Asked,
) -> Result<String> {
    crate::release::require_login(file, asked.send, asked.tries)?;
    let project = &folder_of(file);
    let manifest = Manifest::read(&read(manifest_path)?);
    let manifest = manifest.map_err(|why| one(format!("{}: {why}", manifest_path.display())))?;
    let signer = SignerConfig::from_cli(asked.sign_cmd.clone(), None).map_err(one)?;
    let keys = Keys::new(project).with_signer(signer);
    let command = format!("{file} {}", manifest_path.display());
    let (kept, mut online) = send::begin(
        project,
        &manifest.app,
        &command,
        asked.send,
        None,
        false,
        &keys,
    )?;

    let history = &kept.history;
    let state = online.as_ref().and_then(|it| it.book.as_ref());
    let (last, target) = if to_app {
        let last = history
            .last()
            .ok_or_else(|| one("Nothing was released here yet".into()))?;
        if history.is_to_app(last) {
            return Err(one(format!("Release {last} is back to the app already")));
        }
        (last, BackTo::App)
    } else {
        // One that the server has taken back isn't good, and phones have the one before it already.
        let taken = online.as_ref().map(|it| it.taken_back());
        let taken = taken.unwrap_or_default();
        let usual = match history.last() {
            Some(last) if taken.contains(&last) => "@",
            _ => "@-1",
        };
        let good = history.without(&taken);
        let found = channel::find(to.unwrap_or(usual), &good, state.map(|it| &it.state))?;
        if let Some(slug) = history.preview_of(found) {
            return Err(one(format!(
                "Release {found} (version {}) is a preview (`preview/{slug}`), so you can't go back to it",
                history.version(found)
            )));
        }
        let last = history
            .last()
            .ok_or_else(|| one("Nothing was released here yet".into()))?;
        if history.is_to_app(found) {
            if history.is_to_app(last) {
                return Err(one(format!("Release {last} is back to the app already")));
            }
            (last, BackTo::App)
        } else {
            let code = history.code_of(found);
            if !history.is_to_app(last) && history.code_of(last) == code {
                return Err(one(format!(
                    "Release {last} has the code of release {code} already"
                )));
            }
            (last, BackTo::Release(code))
        }
    };
    if let Some(other) = kept.sent.iter().find(|it| it.app != manifest.app) {
        return Err(one(format!(
            "{} is for {}, and the releases here are for {}",
            manifest_path.display(),
            manifest.app,
            other.app
        )));
    }
    let key = kept.key_for(&keys, file, false, asked.tries)?;
    let before = Before {
        past: &kept.sent,
        history,
        moved: &kept.moved(),
    };
    let about = &About {
        restore: kept.restore()?,
        ..asked.about.clone()
    };
    let plan = match target {
        BackTo::App => {
            let picture = |name| {
                kept.module(name).ok_or_else(|| {
                    let path = file_path(name);
                    let folder = project.join("release");
                    let rel = kept
                        .builds
                        .iter()
                        .map(|build| &build.app.list)
                        .chain(&kept.sent)
                        .flat_map(|list| &list.air_assets)
                        .find(|(_, asset)| asset.name == name)
                        .map(|(rel, _)| format!(" `{rel}`"))
                        .unwrap_or_default();
                    format!(
                        "A picture{rel} of the release inside the app isn't here: {}\n  Fix: copy it from the web server, where it's `{path}`, or from the computer that made the release",
                        folder.join("server").join(&path).display()
                    )
                })
            };
            back_to_app(&kept.builds, &key, &before, now(), about, picture)?
        }
        BackTo::Release(to) => {
            let module = |name| {
                kept.module(name).ok_or_else(|| {
                    let path = file_path(name);
                    let folder = project.join("release");
                    let label = kept
                        .sent
                        .iter()
                        .filter(|it| it.number == to)
                        .flat_map(|it| &it.air_assets)
                        .find(|(_, asset)| asset.name == name)
                        .map(|(rel, _)| format!("A picture `{rel}` of release {to}"))
                        .unwrap_or_else(|| format!("A module of release {to}"));
                    format!(
                        "{label} isn't here: {}\n  Fix: copy it from the web server, where it's `{path}`, or from the computer that made the release",
                        folder.join("server").join(&path).display()
                    )
                })
            };
            back(&kept.builds, &key, &before, to, now(), about, module)?
        }
    };
    let ways = plan.plan.groups.iter().map(|group| &group.way);
    let air = ways.filter_map(|way| match way {
        Way::Air(release) => Some(&**release),
        _ => None,
    });
    let air: Vec<&Release> = air.collect();
    if air.is_empty() {
        let what = match target {
            BackTo::App => "the release inside the app".into(),
            BackTo::Release(to) => described(&kept, to),
        };
        return Err(one(format!(
            "No build gets anything from going back to {what}\n{plan}"
        )));
    }

    let brings = match target {
        BackTo::App => "the release inside each app".into(),
        BackTo::Release(to) => described(&kept, to),
    };
    let mut said = format!(
        "Release {}, version {}, brings back {brings}\nNow it's {}\n",
        plan.plan.number,
        plan.plan.version,
        described(&kept, last)
    );
    let files = changed(&kept, &plan);
    if !files.is_empty() {
        said += &format!("Files that are as they were then: {}\n", files.join(", "));
    }
    said += &plan.to_string();
    said += "The files of the app stay as they are here, so repair them before the next `drip release`\n";
    let has_server = online.is_some();
    let mut send = online.as_mut().filter(|_| asked.send);
    if let Some(online) = send.as_deref() {
        said += &online.will(Some((plan.plan.number, Some(target), None, true)), None)?;
        said += &online.same_as_taken_back(&kept, &air);
    }
    if asked.tries {
        said += "This was only a try: nothing is signed or written\n";
        if !keys.can_sign_first() {
            said += &no_key(file);
        }
        return Ok(said);
    }
    paint::out(said.trim_end());
    if !asked.yes {
        ask("Go back?")?;
    }

    if let Some(online) = send.as_deref_mut() {
        online.confirmed(&kept, &command, None)?;
    }
    let signed = plan.plan.sign(&keys, &kept.builds).map_err(one)?;
    let folder = match send.as_deref() {
        Some(_) => make_waiting(project)?,
        None => project.join("release"),
    };
    let mut said = serve(&folder, &air, &signed, key.turn..key.turn + 1)?;
    let sent = Sent {
        version: plan.plan.version.clone(),
        back_to: Some(target),
        preview: None,
        refresh_of: None,
    };
    // A bug in the old code has the lines that it had, including for `--to-app`.
    note(&folder, &sent, &air, |release| {
        let (_, then) = plan.changes.get(&release.list.made_for)?;
        fs::read(kept.lines_of(then)).ok()
    })?;
    match send {
        Some(online) => said = online.send(project, &kept, &key, None, false, None)?,
        None if has_server => {
            said += "It isn't on the server. `drip release .. --send` sends it\n";
        }
        None => {}
    }
    crate::patches::write(
        &project.join("release"),
        &kept,
        air.iter().map(|it| (&it.list, None)),
    );
    Ok(said)
}

/// Waits for a yes, after everything that will happen was said.
pub fn ask(question: &str) -> Result<()> {
    ask_on(question, false)
}

/// The same on standard error, for a command whose output is for another program.
pub fn ask_on(question: &str, on_errors: bool) -> Result<()> {
    if paint::is_json() || !stdin().is_terminal() {
        return Err(one(
            "Nothing was done, because nobody is here to say yes\n  Fix: add `--yes`".into(),
        ));
    }
    paint::ask(&format!("{question} Type `yes`:"), on_errors);
    let mut answer = String::new();
    let _ = stdin().read_line(&mut answer);
    if matches!(answer.trim(), "yes" | "y") {
        return Ok(());
    }
    Err(one("Nothing was done".into()))
}

/// `release 8, version 42.7, of 2026-12-24 09:30 UTC: Fixes sign-in`
fn described(kept: &Kept, number: u64) -> String {
    let mut out = format!("release {number}, version {}", kept.history.version(number));
    if let Some(list) = kept.sent.iter().find(|it| it.number == number) {
        out += &format!(", of {}", when(list.made_at));
        match kept.history.back_to(number) {
            Some(BackTo::Release(code)) => out += &format!(", with the code of release {code}"),
            Some(BackTo::App) => out += ", back to the app",
            None => {
                if let Some(of) = kept.history.refresh_of(number) {
                    out += &format!(", refresh of release {of}");
                }
            }
        }
        if !list.data.is_empty() {
            out += &format!(": {}", list.short_data());
        }
    }
    out
}

/// The files of the app that some build gets as they were, by the sources that lie next to the lists.
fn changed(kept: &Kept, plan: &Back) -> Vec<String> {
    let mut all = BTreeSet::new();
    for (now, then) in plan.changes.values() {
        let sources = |list: &List| {
            let lines = fs::read(kept.lines_of(list)).ok()?;
            let lines = Lines::decode(&lines)?;
            Some(lines.files().iter().cloned().collect::<BTreeSet<_>>())
        };
        if let (Some(now), Some(then)) = (sources(now), sources(then)) {
            all.extend(now.symmetric_difference(&then).map(|it| it.0.clone()));
        }
    }
    all.into_iter().collect()
}

/// The file with the lines of a release that is given by its name, such as `@-1`, for `drip bug`.
pub fn lines_of(name: &str) -> Result<PathBuf, String> {
    let folder = Path::new("release");
    if !folder.is_dir() {
        return Err(format!(
            "`{name}` is a release, and there is no folder `release` here\n  Fix: run this next to the app's first file"
        ));
    }
    let kept = Kept::read(folder).map_err(|all| all.join("\n"))?;
    let state = channel::state_for(name, Path::new(""), &kept).map_err(|all| all.join("\n"))?;
    let number =
        channel::find(name, &kept.history, state.as_ref()).map_err(|all| all.join("\n"))?;
    let lists = kept.sent.iter().filter(|it| it.number == number);
    let files: Vec<PathBuf> = lists
        .map(|it| kept.lines_of(it))
        .filter(|it| it.exists())
        .collect();
    let Some(first) = files.first() else {
        return Err(format!(
            "The lines of release {number} aren't in release/sent"
        ));
    };
    let bytes = |path| fs::read(path).ok();
    if files.iter().all(|it| bytes(it) == bytes(first)) {
        return Ok(first.clone());
    }
    let files: Vec<String> = files
        .iter()
        .map(|it| format!("  {}", it.display()))
        .collect();
    Err(format!(
        "Release {number} isn't the same for all app builds. Give the file with the short name that the phone tells:\n{}",
        files.join("\n")
    ))
}
