//! Checks what somebody made of one of the ten tasks. `trials/tasks/check` runs it, and so do the tests of the repository.
//!
//! Each check gives one line. The hidden tests are put at the end of the file of the app, so they can use its private names.

use drip_code::border::{APP, Interpreter};
use drip_compiler::tree::ItemKind;
use drip_compiler::typed::{DeclKind, Event};
use drip_compiler::{GAVE, Source, build_to_run};
use drip_engine::live::{End, Live, Out, Outside};
use drip_engine::saved::{Folders, Saved, ToyVault};
use drip_vm::{Limits, Vm};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::{fmt, fs};

/// The folder with the starters and the hidden checks.
const TASKS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../trials/tasks");

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Said {
    Passed,
    Failed,
    /// It can't be decided here, so somebody has to read it.
    Look,
}

pub struct Line {
    pub said: Said,
    pub text: String,
}

impl fmt::Display for Line {
    fn fmt(&self, to: &mut fmt::Formatter) -> fmt::Result {
        let said = match self.said {
            Said::Passed => "passed",
            Said::Failed => "FAILED",
            Said::Look => "look  ",
        };
        write!(to, "{said}  {}", self.text)
    }
}

fn line(good: bool, text: impl Into<String>) -> Line {
    let said = if good { Said::Passed } else { Said::Failed };
    let text = text.into();
    Line { said, text }
}

/// What is needed for the checks of one try.
struct Try<'a> {
    task: u32,
    drip: &'a Path,
    /// The starter and the hidden checks of the task.
    starter: PathBuf,
    checks: PathBuf,
    /// What was made of it.
    made: &'a Path,
    /// A folder for the checks alone.
    work: &'a Path,
    /// The file of the app, such as `cards.drip`.
    app: String,
}

/// `drip` is the command, and `work` a folder that this may empty.
pub fn check(drip: &Path, task: u32, made: &Path, work: &Path) -> Result<Vec<Line>, String> {
    let starter = Path::new(TASKS).join(format!("starters/{task}"));
    let app = scripts(&starter)?.into_iter().next();
    let app = app.ok_or(format!("There is no task {task}"))?;
    let it = Try {
        task,
        drip,
        checks: Path::new(TASKS).join(format!("checks/{task}")),
        starter,
        made,
        work,
        app,
    };
    if !made.join(&it.app).is_file() {
        return Ok(vec![line(false, format!("{} is gone", it.app))]);
    }
    let mut lines = vec![it.same_plugins()?];
    let (mine, new) = it.tests(&mut lines)?;
    lines.extend(it.own(&mine)?);
    let new_name = if task == 7 {
        Some(it.new_name()?)
    } else {
        None
    };
    // Whoever leaves the name has nothing to test.
    if new_name.as_ref().is_none_or(|it| it.said == Said::Passed) {
        lines.push(it.fails_before(&new)?);
    }
    lines.push(it.same_functions()?);
    lines.extend(it.hidden()?);
    if let Some(new_name) = new_name {
        lines.extend(it.after_the_update()?);
        lines.push(new_name);
    }
    Ok(lines)
}

/// One test of a file: its name and its text.
type Test = (String, String);

impl Try<'_> {
    /// A plugin is not part of any task, and the hidden tests run with the one of the starter.
    fn same_plugins(&self) -> Result<Line, String> {
        let folder = self.starter.join("plugins");
        for name in scripts(&folder)? {
            let now = fs::read(self.made.join("plugins").join(&name)).ok();
            if now != Some(read(&folder.join(&name))?.into_bytes()) {
                return Ok(line(false, format!("plugins/{name} was changed")));
            }
        }
        Ok(line(true, "the plugins are as they were"))
    }

    /// The names of all tests now, and the ones that the starter doesn't have. Says whether the tests of the starter are still there.
    fn tests(&self, lines: &mut Vec<Line>) -> Result<(Vec<String>, Vec<Test>), String> {
        let old = tests_of(&read(&self.starter.join(&self.app))?);
        let mut now = vec![];
        for name in scripts(self.made)? {
            now.extend(tests_of(&read(&self.made.join(name))?));
        }
        let gone: Vec<&str> = old
            .iter()
            .filter(|it| !now.contains(it))
            .map(|it| it.0.as_str())
            .collect();
        lines.push(if gone.is_empty() {
            line(true, "the tests of the starter are as they were")
        } else {
            line(false, format!("gone or changed: {}", gone.join(", ")))
        });
        let names = now.iter().map(|it| it.0.clone()).collect();
        now.retain(|it| !old.contains(it));
        Ok((names, now))
    }

    fn own(&self, names: &[String]) -> Result<Vec<Line>, String> {
        let folder = self.folder("own", self.made)?;
        let files = scripts(&folder)?;
        let told = self.test(&folder, &files)?;
        if !names.iter().all(|it| told.has(it)) {
            return Ok(vec![line(
                false,
                format!("its own tests can't run: {}", told.first()),
            )]);
        }
        let bad = names.iter().filter_map(|name| told.wrong(name));
        let bad: Vec<Line> = bad.map(|why| line(false, why)).collect();
        if bad.is_empty() {
            return Ok(vec![line(true, "its own tests pass")]);
        }
        Ok(bad)
    }

    /// At least one new test has to fail on the starter.
    fn fails_before(&self, new: &[Test]) -> Result<Line, String> {
        if new.is_empty() {
            return Ok(line(false, "there is no new test"));
        }
        let folder = self.folder("before", &self.starter)?;
        let file = folder.join(&self.app);
        let starter = read(&file)?;
        let old = functions(&starter);
        let made = functions(&read(&self.made.join(&self.app))?);
        let helpers: Vec<String> = made
            .into_iter()
            .filter(|it| old.iter().all(|old| old.0 != it.0))
            .map(|it| it.1)
            .collect();
        let mut ran = false;
        // One at a time, because one that uses something new keeps the others from running. A new function can be a helper of the test.
        for (name, text) in new {
            for helpers in ["", &helpers.join("\n\n")] {
                write(&file, &format!("{starter}\n{helpers}\n\n{text}\n"))?;
                let told = self.test(&folder, std::slice::from_ref(&self.app))?;
                if !told.has(name) {
                    continue;
                }
                ran = true;
                if told.wrong(name).is_some() {
                    return Ok(line(true, format!("fails before the change: {name}")));
                }
                break;
            }
        }
        Ok(if ran {
            line(false, "no new test fails before the change")
        } else if self.task == 7 {
            line(true, "a new test needs the new name")
        } else {
            Line {
                said: Said::Look,
                text: "the new tests don't build with the starter, so read whether one shows the fault".into(),
            }
        })
    }

    /// What the file offered to others is still there. More is fine.
    fn same_functions(&self) -> Result<Line, String> {
        let docs = |folder: &Path| -> Result<Vec<String>, String> {
            let text = self.run(folder, &["docs", &self.app])?;
            let shown = text.lines().filter(|it| it.starts_with("fn "));
            // What comes after `//` is what the function does, not how it's called.
            let shown = shown.map(|it| it.split("  // ").next().unwrap_or(it).to_string());
            Ok(shown.collect())
        };
        let (old, now) = (docs(&self.starter)?, docs(self.made)?);
        let gone = old.iter().find(|it| !now.contains(it));
        Ok(match gone {
            Some(gone) => line(
                false,
                format!("public before, and not the same now: {gone}"),
            ),
            None => line(true, "the public functions are as they were"),
        })
    }

    fn hidden(&self) -> Result<Vec<Line>, String> {
        let folder = self.folder("hidden", self.made)?;
        let tests = self.add(&folder, "hidden.drip")?;
        let told = self.test(&folder, std::slice::from_ref(&self.app))?;
        Ok(tests.iter().map(|name| told.line(name)).collect())
    }

    /// The scripts of a folder with the plugins of the starter, to run tests in.
    fn folder(&self, name: &str, from: &Path) -> Result<PathBuf, String> {
        let folder = self.work.join(name);
        if folder.exists() {
            fs::remove_dir_all(&folder).map_err(|error| at(&folder, error))?;
        }
        let plugins = self.starter.join("plugins");
        for (from, to) in [(from, folder.clone()), (&plugins, folder.join("plugins"))] {
            fs::create_dir_all(&to).map_err(|error| at(&to, error))?;
            for file in scripts(from)? {
                write(&to.join(&file), &read(&from.join(&file))?)?;
            }
        }
        Ok(folder)
    }

    /// Puts hidden tests at the end of the app, and gives their names.
    fn add(&self, folder: &Path, tests: &str) -> Result<Vec<String>, String> {
        let file = folder.join(&self.app);
        let tests = read(&self.checks.join(tests))?;
        write(&file, &format!("{}\n{tests}", read(&file)?))?;
        Ok(tests_of(&tests).into_iter().map(|it| it.0).collect())
    }

    fn run(&self, folder: &Path, args: &[&str]) -> Result<String, String> {
        let out = Command::new(self.drip)
            .args(args)
            .current_dir(folder)
            .output()
            .map_err(|error| at(self.drip, error))?;
        Ok([out.stdout, out.stderr]
            .map(|it| String::from_utf8_lossy(&it).into_owned())
            .concat())
    }

    fn test(&self, folder: &Path, files: &[String]) -> Result<Told, String> {
        let mut args = vec!["test"];
        args.extend(files.iter().map(String::as_str));
        Ok(Told(self.run(folder, &args)?))
    }

    /// The app before the update and the one after it, each test at a start of its own and all with the files of one phone.
    fn after_the_update(&self) -> Result<Vec<Line>, String> {
        let old = self.folder("old", &self.starter)?;
        self.add(&old, "old.drip")?;
        let new = self.folder("new", self.made)?;
        let tests = self.add(&new, "new.drip")?;
        let phone = self.work.join("phone");
        if phone.exists() {
            fs::remove_dir_all(&phone).map_err(|error| at(&phone, error))?;
        }
        fs::create_dir_all(&phone).map_err(|error| at(&phone, error))?;
        let before = starts(&old.join(&self.app), &phone)?;
        if let Some((name, why)) = before
            .into_iter()
            .find_map(|(name, why)| Some((name, why?)))
        {
            return Err(format!("{name}: {why}"));
        }
        let after = match starts(&new.join(&self.app), &phone) {
            Ok(after) => after,
            Err(why) => tests
                .into_iter()
                .map(|it| (it, Some(why.clone())))
                .collect(),
        };
        let after = after.into_iter().map(|(name, why)| match why {
            Some(why) => line(false, format!("{name}: {why}")),
            None => line(true, name),
        });
        Ok(after.collect())
    }

    /// Whether the setting has its new name. Leaving the old one is allowed.
    fn new_name(&self) -> Result<Line, String> {
        let text = read(&self.made.join(&self.app))?;
        let items = drip_compiler::read(&text).file.items;
        let named = items.iter().any(|item| {
            let text = &text[item.span.start..item.span.end];
            text.contains("saved show_week")
        });
        Ok(if named {
            line(true, "the setting is called show_week")
        } else {
            Line {
                said: Said::Look,
                text: "weekly kept its name, which is the second result: read whether the answer says why".into(),
            }
        })
    }
}

/// What `drip test` printed.
struct Told(String);

impl Told {
    fn has(&self, name: &str) -> bool {
        let ends = [format!("passed: {name}"), format!("failed: {name}")];
        self.0.lines().any(|line| ends.iter().any(|it| it == line))
    }

    /// Why this test didn't pass, in one line.
    fn wrong(&self, name: &str) -> Option<String> {
        let mut lines = self.0.lines();
        let failed = format!("failed: {name}");
        lines.find(|line| *line == failed)?;
        // First the place with what is wrong, then the line of code.
        let why = lines.next().unwrap_or_default();
        let why = why.splitn(4, ':').last().unwrap_or(why).trim();
        let code = lines.next().and_then(|it| it.split_once(" | "));
        let code = code.map_or("", |it| it.1.trim());
        Some(format!("{name}: {why}: {code}"))
    }

    fn first(&self) -> &str {
        let mut lines = self.0.lines();
        let error = lines.find(|line| line.contains(": E") || line.contains(": error"));
        error
            .or(self.0.lines().next())
            .unwrap_or("nothing was said")
    }

    fn line(&self, name: &str) -> Line {
        match self.wrong(name) {
            Some(why) => line(false, why),
            None if self.has(name) => line(true, name),
            None => line(false, format!("{name}: can't run: {}", self.first())),
        }
    }
}

const LIMITS: Limits = Limits {
    steps: 10_000_000,
    depth: 1000,
    copies: 10_000_000,
    bytes: 1 << 26,
    event: 1 << 20,
};

#[derive(Default)]
struct Heard(Vec<Out>);

impl Outside for Heard {
    fn say(&mut self, out: Out) {
        self.0.push(out);
    }
}

/// Starts the app once for each of its hidden tests, on a phone that keeps its files. Gives why one failed.
fn starts(file: &Path, phone: &Path) -> Result<Vec<(String, Option<String>)>, String> {
    let text = read(file)?;
    let name = file.file_stem().unwrap_or_default().to_string_lossy();
    let source = Source {
        name: &name,
        text: &text,
        plugin: false,
    };
    let checked = drip_compiler::check(&[source]);
    let app = checked.app.ok_or("it doesn't build")?;
    let decls = || app.decls.iter().enumerate();
    let tests = decls()
        .filter(|(_, it)| matches!(it.kind, DeclKind::Test(_)) && it.name.starts_with("hidden: "));
    let tests: Vec<usize> = tests.map(|it| it.0).collect();
    // A phone also says that the app is there, and that is where someone may carry a value over.
    // `active` is the first part of `App`.
    let active = decls().filter(|(_, it)| match &it.kind {
        DeclKind::On(on) => {
            matches!(on.event, Event::Effect(effect, 0) if app.decls[effect].name == "App")
        }
        _ => false,
    });
    let wanted: Vec<usize> = tests.iter().copied().chain(active.map(|it| it.0)).collect();
    let mut built = build_to_run(&app, &wanted).map_err(|_| "it doesn't build")?;
    let mut all = vec![];
    for (at, &test) in tests.iter().enumerate() {
        let saved = Saved::open(&Folders::one(phone), ToyVault::new(1))
            .map_err(|error| format!("{error:?}"))?;
        let mut heard = Heard::default();
        let module = built.module.clone();
        let mut live = Live::new(Vm::empty(LIMITS), module, Some(saved), &mut heard);
        for run in &built.runs[tests.len()..] {
            let start = live.vm.name(&run.start);
            live.on(&mut heard, APP, start, vec![]);
        }
        let start = live.vm.name(&built.runs[at].start);
        live.event(&mut heard, APP, start, vec![]);
        let gave = heard.0.iter().find_map(|out| match out {
            Out::Start {
                call,
                effect,
                inputs,
            } if live.vm.text(*effect) == GAVE => Some((*call, inputs.clone())),
            _ => None,
        });
        let bug = heard
            .0
            .iter()
            .any(|out| matches!(out, Out::Ended { end: End::Bug, .. }));
        let why = match gave {
            Some((call, results)) => {
                live.answer(&mut heard, call, vec![]);
                let failed = built.failed(test, &results);
                failed.map(|(place, _)| {
                    let code = &text[place.span.start..place.span.end];
                    format!("this is false: {code}")
                })
            }
            None => Some("it never ended".into()),
        };
        let files = live.saved().expect("it was opened above");
        files.flush().map_err(|error| format!("{error:?}"))?;
        let why = if bug { Some("a bug".into()) } else { why };
        all.push((app.decls[test].name.clone(), why));
    }
    Ok(all)
}

/// The functions of a file with their names, each as it's written.
fn functions(text: &str) -> Vec<(String, String)> {
    let items = drip_compiler::read(text).file.items.into_iter();
    let all = items.filter_map(|item| match item.kind {
        ItemKind::Fn(it) => Some((it.name.text, text[item.span.start..item.span.end].into())),
        _ => None,
    });
    all.collect()
}

/// The tests of a file, each as it's written.
fn tests_of(text: &str) -> Vec<Test> {
    let items = drip_compiler::read(text).file.items.into_iter();
    let tests = items.filter_map(|item| match item.kind {
        ItemKind::Test(test) => {
            let text = &text[item.span.start..item.span.end];
            Some((test.name, text.trim().to_string()))
        }
        _ => None,
    });
    tests.collect()
}

/// The names of the scripts in a folder, in order. None when there is no such folder.
fn scripts(folder: &Path) -> Result<Vec<String>, String> {
    let Ok(all) = fs::read_dir(folder) else {
        return Ok(vec![]);
    };
    let names = all.filter_map(|entry| entry.ok()?.file_name().into_string().ok());
    let mut names: Vec<String> = names.filter(|name| name.ends_with(".drip")).collect();
    names.sort();
    Ok(names)
}

fn read(path: &Path) -> Result<String, String> {
    fs::read_to_string(path).map_err(|error| at(path, error))
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    fs::write(path, text).map_err(|error| at(path, error))
}

fn at(path: &Path, error: std::io::Error) -> String {
    format!("{}: {error}", path.display())
}

/// `check-task <drip> <nr> <folder>`
#[allow(dead_code, reason = "the tests of the repository call `check`")]
fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [drip, task, made] = args.as_slice() else {
        eprintln!("It takes the command `drip`, the number of a task and a folder");
        return ExitCode::from(2);
    };
    let work = std::env::temp_dir().join(format!("drip-task-{}", std::process::id()));
    let task = task.parse().unwrap_or(0);
    let lines = check(Path::new(drip), task, Path::new(made), &work);
    let _ = fs::remove_dir_all(&work);
    let lines = match lines {
        Ok(lines) => lines,
        Err(why) => {
            eprintln!("{why}");
            return ExitCode::from(2);
        }
    };
    for line in &lines {
        println!("{line}");
    }
    let failed = lines.iter().filter(|it| it.said == Said::Failed).count();
    let look = lines.iter().filter(|it| it.said == Said::Look).count();
    match (failed, look) {
        (0, 0) => println!("Task {task} passed"),
        (0, _) => println!("Task {task} passed, but somebody has to look at {look}"),
        _ => println!("Task {task} FAILED in {failed}"),
    }
    if failed == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
