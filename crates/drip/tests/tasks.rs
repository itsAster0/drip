//! The ten tasks of `trials/tasks`. Each starter passes its own tests and does what its task complains about. Its hidden checks let the
//! good solution through, and none of the wrong ones that look right.

use check::{Line, Said, check};
use std::path::{Path, PathBuf};
use std::process::Command;

#[path = "../../../trials/tasks/check.rs"]
mod check;

const TASKS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../trials/tasks");
const DRIP: &str = env!("CARGO_BIN_EXE_drip");

fn folder(name: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("tasks")
        .join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

fn run(command: &mut Command) -> String {
    let out = command.output().unwrap();
    let text = [out.stdout, out.stderr].map(|it| String::from_utf8(it).unwrap());
    assert!(out.status.success(), "{command:?}: {}", text.concat());
    text.concat()
}

/// The starter of a task with one of the solutions, and what the checks say.
fn solved(task: u32, solution: &str) -> Vec<Line> {
    let folder = folder(&format!("{task}-{}", solution.trim_end_matches(".diff")));
    let made = folder.join("made");
    let starter = format!("{TASKS}/starters/{task}");
    run(Command::new("cp").arg("-R").arg(starter).arg(&made));
    if solution != "starter" {
        let diff = format!("{TASKS}/checks/{task}/{solution}");
        run(Command::new("patch")
            .args(["-s", "-p1", "-i", &diff, "-d"])
            .arg(&made));
    }
    check(Path::new(DRIP), task, &made, &folder.join("work")).unwrap()
}

fn is_hidden(line: &Line) -> bool {
    line.text.starts_with("hidden: ")
}

fn shown(lines: &[Line]) -> String {
    lines.iter().map(|line| format!("{line}\n")).collect()
}

/// `starter` is how many hidden tests fail with nothing changed, and `wrong` the same for each wrong solution.
fn task(number: u32, starter: usize, wrong: &[(&str, usize)]) {
    let fails = |lines: &[Line]| {
        let hidden = lines.iter().filter(|it| is_hidden(it));
        hidden.filter(|it| it.said == Said::Failed).count()
    };
    let folder = format!("{TASKS}/checks/{number}");
    let files = std::fs::read_dir(folder).unwrap();
    let names = files.map(|it| it.unwrap().file_name().into_string().unwrap());
    let mut there: Vec<String> = names.filter(|it| it.starts_with("wrong-")).collect();
    there.sort();
    let named: Vec<String> = wrong
        .iter()
        .map(|it| format!("wrong-{}.diff", it.0))
        .collect();
    assert_eq!(there, named);
    assert!(wrong.len() >= 2);

    let lines = solved(number, "starter");
    assert_eq!(fails(&lines), starter, "{}", shown(&lines));

    let lines = solved(number, "good.diff");
    let good = lines.iter().all(|it| it.said == Said::Passed);
    assert!(good, "{}", shown(&lines));

    for (name, count) in wrong {
        let lines = solved(number, &format!("wrong-{name}.diff"));
        assert_eq!(fails(&lines), *count, "{name}\n{}", shown(&lines));
        // It has to look right: it builds, its own tests pass, and it has a new one.
        let rest = lines.iter().filter(|it| !is_hidden(it));
        let rest: Vec<&Line> = rest.filter(|it| it.said != Said::Passed).collect();
        assert!(rest.is_empty(), "{name}\n{}", shown(&lines));
        assert!(!shown(&lines).contains("can't run"), "{}", shown(&lines));
    }
}

#[test]
fn open_the_right_course() {
    task(1, 2, &[("last-one", 1), ("name-and-teacher", 2)]);
}

#[test]
fn preview_an_edit() {
    task(2, 2, &[("all-copied", 1), ("empty-list", 1)]);
}

#[test]
fn keep_the_reason_of_a_failure() {
    task(3, 2, &[("only-offline", 1), ("only-words", 2)]);
}

#[test]
fn repair_a_sum_for_labs() {
    task(4, 3, &[("rounded-down", 1), ("together", 1)]);
}

#[test]
fn show_a_grade_that_may_be_missing() {
    task(5, 1, &[("one-word", 1), ("zero-is-pending", 1)]);
}

#[test]
fn draw_without_waiting() {
    task(6, 5, &[("still-a-source", 4), ("tap-on-the-card", 1)]);
}

/// Leaving the old name passes too, but somebody has to read why.
#[test]
fn rename_a_setting() {
    task(7, 0, &[("either-one", 2), ("renamed", 2)]);
    let lines = solved(7, "starter");
    let look = lines.iter().filter(|it| it.said == Said::Look);
    let look: Vec<&str> = look.map(|it| it.text.as_str()).collect();
    let kept = matches!(look[..], [it] if it.starts_with("weekly kept its name"));
    assert!(
        kept && lines.iter().all(|it| it.said != Said::Failed),
        "{}",
        shown(&lines)
    );
}

#[test]
fn switch_semesters_while_loading() {
    let wrong = [
        ("one-after-the-other", 2),
        ("one-term", 1),
        ("state-of-the-app", 1),
    ];
    task(8, 2, &wrong);
}

#[test]
fn share_one_part() {
    let wrong = [
        ("one-for-all", 1),
        ("only-the-timetable", 3),
        ("two-switches", 1),
    ];
    task(9, 4, &wrong);
}

#[test]
fn lose_a_reply() {
    let wrong = [
        ("first-list-decides", 1),
        ("gone-with-the-page", 2),
        ("still-sent-again", 3),
    ];
    task(10, 5, &wrong);
}

/// Everything in `trials/tasks` is written as `drip fmt` does.
#[test]
fn the_files_are_formatted() {
    let mut folders = vec![PathBuf::from(TASKS)];
    let mut seen = 0;
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|it| it == "drip") {
                let code = std::fs::read_to_string(&path).unwrap();
                assert_eq!(
                    drip_compiler::format(&code).unwrap(),
                    code,
                    "{}",
                    path.display()
                );
                seen += 1;
            }
        }
    }
    assert!(seen >= 20, "{seen}");
}

/// Somebody who tries a task gets the starter, its text and `drip`, and no word of what is checked.
#[test]
fn a_folder_for_a_try() {
    let folder = folder("start");
    let start = |task: u32| {
        let made = folder.join(task.to_string());
        let mut command = Command::new(format!("{TASKS}/start"));
        run(command.arg(task.to_string()).arg(&made).env("DRIP", DRIP));
        let mut names: Vec<String> = std::fs::read_dir(&made)
            .unwrap()
            .map(|it| it.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        (made, names)
    };
    let (made, names) = start(6);
    assert_eq!(names, ["TASK.md", "cards.drip", "drip", "plugins"]);
    let text = std::fs::read_to_string(made.join("TASK.md")).unwrap();
    assert!(text.starts_with("# 6. Draw without waiting\n"), "{text}");
    assert!(text.contains("./drip guide"), "{text}");
    assert!(text.contains("the files in `plugins`"), "{text}");
    assert!(
        !text.contains("Rename a setting") && !text.contains("check.rs"),
        "{text}"
    );
    run(Command::new("./drip")
        .args(["test", "cards.drip"])
        .current_dir(&made));

    // That app is in use, so its tool knows the old name.
    let (made, names) = start(7);
    let there = [
        ".keys",
        "AndroidManifest.xml",
        "TASK.md",
        "app.drip",
        "drip",
        "release",
    ];
    assert_eq!(names, there);
    // It has no plugins, so its rules don't speak of them.
    let text = std::fs::read_to_string(made.join("TASK.md")).unwrap();
    assert!(text.contains("Leave the tests that are there and the public functions as they are."));
    assert!(!text.contains("plugins"), "{text}");
    let app = std::fs::read_to_string(made.join("app.drip")).unwrap();
    std::fs::write(made.join("app.drip"), app.replace("weekly", "show_week")).unwrap();
    let out = Command::new("./drip")
        .args(["release", "app.drip", "AndroidManifest.xml"])
        .current_dir(&made)
        .output()
        .unwrap();
    let text = String::from_utf8(out.stderr).unwrap();
    assert!(text.contains("saved `app.weekly` is gone"), "{text}");
}
