//! Looks whether somebody else has made a release that isn't here yet. Two developers would otherwise both make release 9, and phones
//! would keep the first of them. It asks git, and changes no file, branch or setting: a fetch only brings what git knows of the server.

use crate::native::files_in;
use crate::release::{Result, one};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread::{self, sleep};
use std::time::{Duration, Instant};

/// How long the server may take. After that the release goes on without it.
const PATIENCE: Duration = Duration::from_secs(20);

/// Stops when the upstream branch has a release that is missing here, or another one with the same number. When nobody can be asked, it
/// says so beside the results and goes on, because a repair has to go out without git too. When the server was asked, nobody has to hear that.
pub fn look(project: &Path, asked: bool) -> Result<()> {
    let project = if project.as_os_str().is_empty() {
        Path::new(".")
    } else {
        project
    };
    let not = |why: &str| {
        if !asked {
            eprintln!("Nobody else's releases were looked for, because {why}");
        }
        Ok(())
    };
    let line = |args: &[&str]| {
        let out = git(project, args, &[])?;
        Some(String::from_utf8_lossy(&out).trim().to_string())
    };
    let Some(top) = line(&["rev-parse", "--show-toplevel"]) else {
        return not("this folder isn't in git");
    };
    let names = ["rev-parse", "--abbrev-ref", "@{upstream}"];
    let (Some(upstream), Some(branch)) = (line(&names), line(&["symbolic-ref", "--short", "HEAD"]))
    else {
        return not("this branch has no upstream in git");
    };
    let remote = line(&["config", &format!("branch.{branch}.remote")]);
    let fetch = [
        // No work in the background, no other branches gone, and nothing asked for.
        "-c",
        "gc.auto=0",
        "-c",
        "maintenance.auto=false",
        "fetch",
        "--quiet",
        "--no-prune",
        "--no-tags",
        "--no-recurse-submodules",
        "--no-write-fetch-head",
        remote.as_deref().unwrap_or("origin"),
    ];
    if git(project, &fetch, &[]).is_none() {
        return not(&format!("git can't reach {upstream}"));
    }
    let tree = ["ls-tree", "-r", "-z", "@{upstream}", "release/sent/"];
    let Some(theirs) = git(project, &tree, &[]) else {
        return not(&format!("git can't read {upstream}"));
    };
    let theirs = String::from_utf8_lossy(&theirs).into_owned();
    // `100644 blob <hash>\t<path>`
    let theirs = theirs.split('\0').filter_map(|line| {
        let (about, path) = line.split_once('\t')?;
        let is_list = path.ends_with(".list");
        is_list.then(|| (path.to_string(), about.rsplit(' ').next().unwrap_or("")))
    });
    let theirs: BTreeMap<String, &str> = theirs.collect();
    let ours = ours(project, Path::new(&top))?;
    let missing = theirs.keys().filter(|it| !ours.contains_key(*it));
    let missing = numbers(missing);
    if !missing.is_empty() {
        return Err(one(format!(
            "{upstream} has {missing}, which isn't here\n  Fix: get it first (`git pull`)"
        )));
    }
    let other = theirs.iter().filter(|(path, hash)| ours[*path] != **hash);
    let other = numbers(other.map(|it| it.0));
    if !other.is_empty() {
        return Err(one(format!(
            "{upstream} has another {other} than this folder, so two people made it\n  \
             Fix: get theirs (`git pull`), keep their files in `release`, and make yours again. It gets the next number"
        )));
    }
    Ok(())
}

/// Each list here, with the name that git gives to what is in it. `top` is the folder of the repository.
fn ours(project: &Path, top: &Path) -> Result<BTreeMap<String, String>> {
    let folder = project.join("release/sent");
    if !folder.is_dir() {
        return Ok(BTreeMap::new());
    }
    let files = files_in(&folder).map_err(one)?;
    let names = files.iter().filter_map(|it| it.file_name()?.to_str());
    let names = names.filter(|it| it.ends_with(".list"));
    let paths: Vec<String> = names.map(|it| format!("release/sent/{it}")).collect();
    if paths.is_empty() {
        return Ok(BTreeMap::new());
    }
    let not = || one("git can't read release/sent".into());
    // Git reads these from the top of the repository, also when the app is in a folder of it.
    let inside = git(project, &["rev-parse", "--show-prefix"], &[]).ok_or_else(not)?;
    let inside = String::from_utf8_lossy(&inside);
    let inside = inside.trim_end_matches('\n');
    let input: String = paths.iter().map(|it| format!("{inside}{it}\n")).collect();
    let hashes = git(top, &["hash-object", "--stdin-paths"], input.as_bytes());
    let hashes = hashes.ok_or_else(not)?;
    let hashes = String::from_utf8_lossy(&hashes).into_owned();
    let hashes = hashes.lines().map(str::to_string);
    Ok(paths.into_iter().zip(hashes).collect())
}

/// `release 9` or `releases 9, 10`, from the names of their lists.
fn numbers<'a>(paths: impl Iterator<Item = &'a String>) -> String {
    let numbers = paths.filter_map(|path| {
        let name = path.rsplit('/').next()?;
        name.split(['-', '.']).next()?.parse().ok()
    });
    let mut numbers: Vec<u64> = numbers.collect();
    numbers.sort_unstable();
    numbers.dedup();
    let all: Vec<String> = numbers.iter().map(u64::to_string).collect();
    match all.len() {
        0 => String::new(),
        1 => format!("release {}", all[0]),
        _ => format!("releases {}", all.join(", ")),
    }
}

/// What git says, or nothing when it fails, isn't there or takes too long.
fn git(folder: &Path, args: &[&str], input: &[u8]) -> Option<Vec<u8>> {
    let mut command = Command::new("git");
    let command = command
        .args(args)
        .current_dir(folder)
        // Without a password that it knows already it fails, and doesn't wait for one.
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = command.spawn().ok()?;
    let (mut to, mut from) = (child.stdin.take()?, child.stdout.take()?);
    let input = input.to_vec();
    // Both at once, or a long answer and a long question would wait for each other.
    let asks = thread::spawn(move || to.write_all(&input));
    let answer = thread::spawn(move || {
        let mut out = vec![];
        from.read_to_end(&mut out).map(|_| out)
    });
    let start = Instant::now();
    let good = loop {
        match child.try_wait().ok()? {
            Some(status) => break status.success(),
            None if start.elapsed() > PATIENCE => {
                let _ = child.kill();
                let _ = child.wait();
                // What it started itself may still hold the pipes, so nobody waits for those.
                return None;
            }
            None => sleep(Duration::from_millis(5)),
        }
    };
    let _ = asks.join();
    good.then(|| answer.join().ok()?.ok())?
}
