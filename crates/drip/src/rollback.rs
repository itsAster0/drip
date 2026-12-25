//! `drip rollback`: a new release with the code of an older one. drip-release decides what goes to whom, and what that does to saved
//! values. This names the releases, asks and keeps the files: "Going back" in `docs/release.md`.

use crate::others;
use crate::release::{
    Asked, Kept, Result, asked, folder_of, has_languages, no_key, now, one, read, say,
};
use drip_compiler::Lines;
use drip_engine::release::{List, file_path};
use drip_release::{Back, Before, Keys, Manifest, Release, Sent, Way, back};
use std::collections::BTreeSet;
use std::fs;
use std::io::{IsTerminal, Write, stdin, stdout};
use std::path::{Path, PathBuf};

/// What follows `drip rollback`. `None` when it isn't as the help says.
pub fn command(args: &[String]) -> Option<bool> {
    let asked = match asked(args, true)? {
        Ok(asked) => asked,
        Err(why) => return Some(say(Err(why))),
    };
    let [file, manifest] = &asked.files[..] else {
        return None;
    };
    Some(say(go_back(file, Path::new(manifest), &asked)))
}

/// The scripts aren't read, because a mistake in them mustn't keep anybody from going back.
fn go_back(file: &str, manifest_path: &Path, asked: &Asked) -> Result<String> {
    let project = folder_of(file);
    let manifest = Manifest::read(&read(manifest_path)?);
    let manifest = manifest.map_err(|why| one(format!("{}: {why}", manifest_path.display())))?;
    let texts = languages(project);
    has_languages(&asked.about, texts.iter().map(String::as_str))?;
    others::look(project)?;
    let kept = Kept::read(&project.join("release"))?;
    let history = &kept.history;
    let to = history.find(asked.to.as_deref().unwrap_or("@-1"));
    let to = history.code_of(to.map_err(one)?);
    let last = history.last().expect("one was found");
    if history.code_of(last) == to {
        return Err(one(format!(
            "Release {last} has the code of release {to} already"
        )));
    }
    if let Some(other) = kept.sent.iter().find(|it| it.app != manifest.app) {
        return Err(one(format!(
            "{} is for {}, and the releases here are for {}",
            manifest_path.display(),
            manifest.app,
            other.app
        )));
    }
    let keys = Keys::new(project);
    let key = kept.key_for(&keys, file, false, asked.tries)?;
    let before = Before {
        past: &kept.sent,
        history,
        moved: &kept.moved(),
    };
    let module = |name| {
        kept.module(name).ok_or_else(|| {
            let path = file_path(name);
            let folder = project.join("release");
            format!(
                "A module of release {to} isn't here: {}\n  Fix: copy it from the web server, where it's `{path}`, or from the computer that made the release",
                folder.join("server").join(&path).display()
            )
        })
    };
    let plan = back(&kept.builds, &key, &before, to, now(), &asked.about, module)?;
    let ways = plan.plan.groups.iter().map(|group| &group.way);
    let air = ways.filter_map(|way| match way {
        Way::Air(release) => Some(&**release),
        _ => None,
    });
    let air: Vec<&Release> = air.collect();
    if air.is_empty() {
        return Err(one(format!(
            "No build gets anything from going back to {}\n{plan}",
            described(&kept, to)
        )));
    }

    let mut said = format!(
        "Release {}, version {}, brings back {}\nNow it's {}\n",
        plan.plan.number,
        plan.plan.version,
        described(&kept, to),
        described(&kept, last)
    );
    let files = changed(&kept, &plan);
    if !files.is_empty() {
        said += &format!("Files that are as they were then: {}\n", files.join(", "));
    }
    said += &plan.to_string();
    said +=
        "The files of the app stay as they are here, so repair them before the next `drip release`";
    if asked.tries {
        said += "\nThis was only a try: nothing is signed or written\n";
        if !keys.has_first() {
            said += &no_key(file);
        }
        return Ok(said);
    }
    println!("{said}");
    if !asked.yes {
        ask()?;
    }

    let signed = plan.plan.sign(&keys, &kept.builds).map_err(one)?;
    let said = kept.serve(&air, &signed, key.turn..key.turn + 1)?;
    let sent = Sent {
        version: plan.plan.version.clone(),
        back_to: Some(to),
    };
    // A bug in the old code has the lines that it had.
    let lines = plan.changes.values().map(|(_, then)| then);
    let lines: Vec<&List> = lines.collect();
    kept.note(&sent, &air, |module| {
        let from = lines
            .iter()
            .find(|it| it.files.iter().any(|it| it.name == *module))?;
        fs::read(kept.lines_of(from)).ok()
    })?;
    Ok(said)
}

fn ask() -> Result<()> {
    if !stdin().is_terminal() {
        return Err(one(
            "Nothing was done, because nobody is here to say yes\n  Fix: add `--yes`".into(),
        ));
    }
    print!("Go back? Type `yes`: ");
    let _ = stdout().flush();
    let mut answer = String::new();
    let _ = stdin().read_line(&mut answer);
    if matches!(answer.trim(), "yes" | "y") {
        return Ok(());
    }
    Err(one("Nothing was done".into()))
}

/// The languages of the files in `texts`.
fn languages(project: &Path) -> Vec<String> {
    let files = fs::read_dir(project.join("texts")).into_iter().flatten();
    let paths = files.flatten().map(|it| it.path());
    let texts = paths.filter(|it| it.extension().is_some_and(|it| it == "txt"));
    let names = texts.filter_map(|it| Some(it.file_stem()?.to_str()?.to_string()));
    names.collect()
}

/// `release 8, version 42.7, of 2026-12-24 09:30 UTC: Fixes sign-in`
fn described(kept: &Kept, number: u64) -> String {
    let mut out = format!("release {number}, version {}", kept.history.version(number));
    if let Some(list) = kept.sent.iter().find(|it| it.number == number) {
        out += &format!(", of {}", when(list.made_at));
        let code = kept.history.code_of(number);
        if code != number {
            out += &format!(", with the code of release {code}");
        }
        let note = list.notes.get(drip_compiler::ORIGINAL);
        if let Some(note) = note.or_else(|| list.notes.values().next()) {
            out += &format!(": {note}");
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

/// `2026-12-24 09:30 UTC`, from seconds since 1970. Two releases of one day have to look different.
fn when(seconds: u64) -> String {
    let (days, rest) = (seconds / 86_400, seconds % 86_400);
    // Counted from 1 March of the year 0, so that a leap day is the last of its year. 400 years always have the same days.
    let days = days + 719_468;
    let (ages, day) = (days / 146_097, days % 146_097);
    let year = (day - day / 1_460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let day = day - (153 * month + 2) / 5 + 1;
    let (month, next) = if month < 10 {
        (month + 3, 0)
    } else {
        (month - 9, 1)
    };
    let year = ages * 400 + year + next;
    let (hour, minute) = (rest / 3_600, rest % 3_600 / 60);
    format!("{year}-{month:02}-{day:02} {hour:02}:{minute:02} UTC")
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
    let number = kept.history.find(name)?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_date_is_right_around_leap_days() {
        for (seconds, shown) in [
            (0, "1970-01-01 00:00 UTC"),
            (951_782_399, "2000-02-28 23:59 UTC"),
            (951_782_400, "2000-02-29 00:00 UTC"),
            (951_868_800, "2000-03-01 00:00 UTC"),
            (1_704_067_199, "2023-12-31 23:59 UTC"),
            (1_798_212_600, "2026-12-25 15:30 UTC"),
            (4_107_542_400, "2100-03-01 00:00 UTC"),
        ] {
            assert_eq!(when(seconds), shown);
        }
    }
}
