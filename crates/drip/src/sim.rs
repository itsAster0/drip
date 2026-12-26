//! `drip sim`: runs an app's tests in many other orders to find timing, order and restart bugs.
//! `docs/sim.md` says what it disturbs, what counts as a fault, and how failures are made small.

mod replay;
mod rng;
mod run;
mod shrink;
mod trace;

use crate::app::{App, load};
use crate::count;
use crate::json;
use crate::live::fetches;
use crate::native::{can, unanswered};
use crate::run::{checked, main_of, tests_of};
use drip_compiler::typed::{self, DeclKind, EffectKind, Id, Type};
use drip_compiler::{Built, Looked, Why, build_for, build_to_run, place, quoted, show_place};
use rng::Rng;
use run::{EffectMeta, InvariantMeta, Plan, TestMeta, record_replay, run_one};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use trace::{ALL_CHECKS, ALL_FAULTS, Fault, Stats};

/// Default number of runs per test, wall-clock cap, and max injected actions per run.
const DEFAULT_RUNS: usize = 200;
const DEFAULT_TIME: Duration = Duration::from_secs(10);
const DEFAULT_STEPS: usize = 40;
const DEFAULT_SEED: u64 = 1;

struct Options {
    file: String,
    test: Option<String>,
    seed: u64,
    runs: usize,
    time: Option<Duration>,
    replay_dir: PathBuf,
    as_json: bool,
}

/// `drip sim app.drip [test] [--seed <n>] [--runs <n>] [--time <dur>] [--replay <dir>] [--json]`.
pub fn command(args: &[String]) -> Option<bool> {
    let options = parse_args(args)?;
    let (apps, problems) = load(&[&options.file]);
    for problem in &problems {
        eprintln!("{problem}");
    }
    let Some(app) = apps.first().filter(|_| problems.is_empty()) else {
        return Some(false);
    };
    Some(simulate(app, &options))
}

fn parse_args(args: &[String]) -> Option<Options> {
    let mut seed = DEFAULT_SEED;
    let mut runs = DEFAULT_RUNS;
    let mut time = Some(DEFAULT_TIME);
    let mut time_set = false;
    let mut runs_set = false;
    let mut replay_dir = std::env::temp_dir();
    let mut as_json = false;
    let mut positional: Vec<&String> = vec![];
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        match arg {
            "--json" => {
                as_json = true;
                i += 1;
            }
            "--seed" => {
                seed = args.get(i + 1)?.parse().ok()?;
                i += 2;
            }
            "--runs" => {
                runs = args.get(i + 1)?.parse().ok()?;
                if runs == 0 {
                    return None;
                }
                runs_set = true;
                i += 2;
            }
            "--time" => {
                time = parse_duration(args.get(i + 1)?)?;
                time_set = true;
                i += 2;
            }
            "--replay" => {
                replay_dir = PathBuf::from(args.get(i + 1)?);
                i += 2;
            }
            _ if arg.starts_with("--seed=") => {
                seed = arg["--seed=".len()..].parse().ok()?;
                i += 1;
            }
            _ if arg.starts_with("--runs=") => {
                runs = arg["--runs=".len()..].parse().ok()?;
                if runs == 0 {
                    return None;
                }
                runs_set = true;
                i += 1;
            }
            _ if arg.starts_with("--time=") => {
                time = parse_duration(&arg["--time=".len()..])?;
                time_set = true;
                i += 1;
            }
            _ if arg.starts_with("--replay=") => {
                replay_dir = PathBuf::from(&arg["--replay=".len()..]);
                i += 1;
            }
            _ if arg.starts_with('-') => return None,
            _ => {
                positional.push(&args[i]);
                i += 1;
            }
        }
    }
    // `--runs N` without `--time` runs all N deterministically (for CI).
    if runs_set && !time_set {
        time = None;
    }
    let (file, test) = match positional.as_slice() {
        [file] => ((*file).clone(), None),
        [file, test] => ((*file).clone(), Some((*test).clone())),
        _ => return None,
    };
    Some(Options {
        file,
        test,
        seed,
        runs,
        time,
        replay_dir,
        as_json,
    })
}

fn parse_duration(raw: &str) -> Option<Option<Duration>> {
    let raw = raw.trim();
    if raw == "0" || raw == "0s" || raw == "0ms" {
        return Some(None);
    }
    if let Some(ms) = raw.strip_suffix("ms") {
        let n: u64 = ms.parse().ok()?;
        return Some((n > 0).then(|| Duration::from_millis(n)));
    }
    if let Some(s) = raw.strip_suffix('s') {
        let n: u64 = s.parse().ok()?;
        return Some((n > 0).then(|| Duration::from_secs(n)));
    }
    if let Some(m) = raw.strip_suffix('m') {
        let n: u64 = m.parse().ok()?;
        return Some((n > 0).then(|| Duration::from_secs(n * 60)));
    }
    let n: u64 = raw.parse().ok()?;
    Some((n > 0).then(|| Duration::from_secs(n)))
}

fn simulate(app: &App, options: &Options) -> bool {
    let Some(mut typed) = checked(app) else {
        return false;
    };
    typed.looked_into = true;
    typed.sim = true;

    let mut tests = tests_of(app, &typed);
    if let Some(filter) = &options.test {
        let exact: Vec<Id> = tests
            .iter()
            .copied()
            .filter(|&id| typed.decls[id].name == *filter)
            .collect();
        if !exact.is_empty() {
            tests = exact;
        } else {
            tests.retain(|&id| typed.decls[id].name.contains(filter.as_str()));
        }
    }
    if tests.is_empty() {
        eprintln!("{} has no matching tests to simulate", app.files[0].path);
        return false;
    }

    let invariants: Vec<Id> = (0..typed.decls.len())
        .filter(|&id| {
            let d = &typed.decls[id];
            d.file < app.given && matches!(d.kind, DeclKind::Always(_))
        })
        .collect();

    let main_id = main_of(app, &typed).ok();
    let mut wanted = tests.clone();
    wanted.extend(&invariants);
    if let Some(main_id) = main_id {
        wanted.push(main_id);
    }

    let mut built = match build_to_run(&typed, &wanted) {
        Ok(built) => built,
        Err(errors) => {
            let shown = app.shown();
            for error in &errors {
                eprintln!("{}", error.show_in(&shown).trim_end());
            }
            return false;
        }
    };

    let plan = build_plan(app, &typed, &built, &tests, &invariants, main_id);
    if plan.tests.is_empty() {
        eprintln!("No tests in {} can run yet", app.files[0].path);
        return false;
    }

    let total_jobs = plan.tests.len() * options.runs;
    let jobs: Vec<(usize, usize)> = (0..plan.tests.len())
        .flat_map(|t| (0..options.runs).map(move |r| (t, r)))
        .collect();

    let next_job = AtomicUsize::new(0);
    let timed_out = AtomicBool::new(false);
    let started = Instant::now();
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .min(total_jobs.max(1));

    let mut all_faults: Vec<(usize, usize, Fault)> = vec![];
    let mut total_stats = Stats::default();

    std::thread::scope(|scope| {
        let mut handles = vec![];
        for _ in 0..threads {
            let plan = &plan;
            let jobs = &jobs;
            let next_job = &next_job;
            let timed_out = &timed_out;
            let limit = options.time;
            let master = options.seed;
            handles.push(scope.spawn(move || {
                let mut local_faults = vec![];
                let mut local_stats = Stats::default();
                loop {
                    if let Some(cap) = limit
                        && started.elapsed() >= cap
                    {
                        timed_out.store(true, Ordering::Relaxed);
                        break;
                    }
                    let idx = next_job.fetch_add(1, Ordering::Relaxed);
                    if idx >= jobs.len() {
                        break;
                    }
                    let (t, r) = jobs[idx];
                    let seed = Rng::for_run(master, t, r).next_u64();
                    let res = run_one(plan, t, seed, None);
                    local_stats.add(&res.stats);
                    if let Some(fault) = res.fault {
                        local_faults.push((t, r, fault));
                    }
                }
                (local_faults, local_stats)
            }));
        }
        for h in handles {
            let (faults, stats) = h.join().expect("sim worker did not panic");
            all_faults.extend(faults);
            total_stats.add(&stats);
        }
    });

    // Sort deterministically by `(test_index, run_index)` so output is identical across CPU counts.
    all_faults.sort_by_key(|(t, r, _)| (*t, *r));
    let mut unique: Vec<Fault> = deduplicate(all_faults.into_iter().map(|(_, _, f)| f))
        .into_iter()
        .map(|f| shrink::shrink(&plan, f))
        .collect();

    // Decode `always` check failures (private values are already omitted by `Built::failed`).
    for fault in &mut unique {
        if let Some((inv_id, results)) = fault.report.take()
            && let Some((place, why)) = built.failed(inv_id, &results)
        {
            fault.spot = Some(place);
            fault.detail = format_always_failure(app, place, &why);
        }
    }

    // Export a `drip replay 1` file for each minimized fault when the app can build for a phone.
    if !unique.is_empty()
        && let Some(phone_module) = silent_phone_module(app)
    {
        for (i, fault) in unique.iter_mut().enumerate() {
            let log = record_replay(&plan, fault.test_index, fault.seed, &fault.schedule);
            if let Some(path) =
                replay::write_file(&options.replay_dir, &phone_module, fault.seed, i + 1, &log)
            {
                fault.replay_path = Some(path.display().to_string());
            }
        }
    }

    let stopped_early = timed_out.load(Ordering::Relaxed) && total_stats.runs < total_jobs;
    if options.as_json {
        println!(
            "{}",
            format_json(
                &plan,
                &unique,
                &total_stats,
                options,
                total_jobs,
                stopped_early
            )
        );
    } else {
        print_report(
            &plan,
            &unique,
            &total_stats,
            options,
            total_jobs,
            stopped_early,
        );
    }
    unique.is_empty()
}

fn build_plan(
    app: &App,
    typed: &typed::App,
    built: &Built,
    tests: &[Id],
    invariants: &[Id],
    main_id: Option<Id>,
) -> Plan {
    let mut test_metas = vec![];
    for (at, &id) in tests.iter().enumerate() {
        let run = &built.runs[at];
        if run.func.is_err() {
            continue;
        }
        test_metas.push(TestMeta {
            name: typed.decls[id].name.clone(),
            start: run.start.clone(),
            earlier: run.earlier.clone(),
            setup: run.setup.clone(),
        });
    }
    let mut inv_metas = vec![];
    for (offset, &id) in invariants.iter().enumerate() {
        let run = &built.runs[tests.len() + offset];
        if run.func.is_err() {
            continue;
        }
        let decl = &typed.decls[id];
        inv_metas.push(InvariantMeta {
            id,
            name: decl.name.clone(),
            start: run.start.clone(),
            spot: drip_compiler::Spot {
                file: decl.file,
                span: decl.span,
                site: 0,
            },
        });
    }
    let main_start = main_id.and_then(|_| {
        let run = built.runs.last()?;
        run.func.is_ok().then(|| run.start.clone())
    });

    let (effects, real_effects) = collect_effects(typed);
    let languages: Vec<String> = app.texts.iter().map(|t| t.name.clone()).collect();
    let plugin_files: Vec<bool> = app.files.iter().map(|f| f.plugin).collect();
    let drawn = built.drawn_all().collect();
    let test_funcs: HashSet<usize> = (0..built.module.funcs.len())
        .filter(|&f| {
            built
                .owner(f)
                .is_some_and(|id| matches!(typed.decls[id].kind, DeclKind::Test(_)))
        })
        .collect();

    Plan {
        module: built.module.clone(),
        main_start,
        fetches: fetches(&built.module),
        effects,
        real_effects,
        lines: built.lines(&app.shown()),
        drawn,
        test_funcs,
        invariants: inv_metas,
        languages,
        plugin_files,
        tests: test_metas,
        faults: ALL_FAULTS.to_vec(),
        checks: ALL_CHECKS.to_vec(),
        max_steps: DEFAULT_STEPS,
    }
}

/// Collects every effect call and fallible function's error enum cases from `typed::App`, plus the set of genuine effect call names.
fn collect_effects(typed: &typed::App) -> (HashMap<String, EffectMeta>, HashSet<String>) {
    let mut out = HashMap::new();
    let mut real_effects = HashSet::new();
    let std_error_id = typed
        .decls
        .iter()
        .position(|d| d.name == "Error" && typed.files[d.file].from == typed::From::Language);

    let cases_of = |kind: Id| -> Vec<(usize, String, bool)> {
        let DeclKind::Enum { cases, .. } = &typed.decls[kind].kind else {
            return vec![];
        };
        let is_std = Some(kind) == std_error_id;
        cases
            .iter()
            .enumerate()
            .map(|(i, c)| {
                // Per Drip spec: `.Offline`, `.Denied` and `.Full` surely had no effect;
                // `.TimedOut` and `.Failed` may have had an effect.
                let may_effect = if is_std {
                    matches!(c.name.as_str(), "TimedOut" | "Failed")
                } else {
                    matches!(c.name.as_str(), "TimedOut" | "Failed" | "Unknown")
                };
                (i, c.name.clone(), may_effect)
            })
            .collect()
    };

    for (id, decl) in typed.decls.iter().enumerate() {
        match &decl.kind {
            DeclKind::Effect { calls, .. } => {
                for (part, call) in calls.iter().enumerate() {
                    if let EffectKind::Call { result, .. } = &call.kind {
                        let name = typed.effect_name(id, part);
                        real_effects.insert(name.clone());
                        if let Type::OrError(_, kind) = result {
                            out.insert(
                                name,
                                EffectMeta {
                                    cases: cases_of(*kind),
                                },
                            );
                        }
                    }
                }
            }
            DeclKind::Fn(func) => {
                if let Type::OrError(_, kind) = &func.result {
                    let name = typed.path(id);
                    out.insert(
                        name,
                        EffectMeta {
                            cases: cases_of(*kind),
                        },
                    );
                }
            }
            _ => {}
        }
    }
    (out, real_effects)
}

fn silent_phone_module(app: &App) -> Option<drip_code::Checked> {
    let (Some(mut typed), errors) = app.check() else {
        return None;
    };
    if errors.iter().any(|e| !e.warning) {
        return None;
    }
    typed.asks_user = crate::needs::asked(app, &typed).ok()?;
    let main = main_of(app, &typed).ok()?;
    let has = |of, part| can(&typed, of, part);
    let built = build_for(&typed, &[main], &has).ok()?;
    if !unanswered(app, &typed, &built).is_empty() || built.runs.iter().any(|r| r.func.is_err()) {
        return None;
    }
    Some(built.module)
}

fn format_always_failure(app: &App, place: drip_compiler::Spot, why: &Why) -> String {
    let shown = app.shown();
    let mut lines = vec![];
    match why {
        Why::Error(message) => {
            lines.push(
                show_place(
                    &shown,
                    place.file,
                    place.span,
                    &format!("It ended with an error: {message}"),
                )
                .trim_end()
                .to_string(),
            );
        }
        Why::Check(halves) => {
            for half in halves {
                let was = if half.was { "true" } else { "false" };
                lines.push(
                    show_place(
                        &shown,
                        half.place.file,
                        half.place.span,
                        &format!("This is {was}"),
                    )
                    .trim_end()
                    .to_string(),
                );
                if let Looked::Sides(left, right) = &half.looked {
                    lines.push(format!("Left:  {left}"));
                    lines.push(format!("Right: {right}"));
                }
            }
        }
    }
    lines.join("\n")
}

fn deduplicate(faults: impl Iterator<Item = Fault>) -> Vec<Fault> {
    let mut unique: Vec<Fault> = vec![];
    for fault in faults {
        let key = fault.dedup_key();
        if let Some(old) = unique.iter_mut().find(|it| it.dedup_key() == key) {
            old.other_ways += 1;
            if fault.steps.len() < old.steps.len() {
                let ways = old.other_ways;
                *old = fault;
                old.other_ways = ways;
            }
        } else {
            unique.push(fault);
        }
    }
    unique
}

fn print_report(
    plan: &Plan,
    faults: &[Fault],
    stats: &Stats,
    options: &Options,
    total_jobs: usize,
    stopped_early: bool,
) {
    for fault in faults {
        let at = fault
            .spot
            .map(|s| format!(" ({})", plan.format_spot(s)))
            .unwrap_or_default();
        let more = if fault.other_ways > 0 {
            format!(
                " (and {} other {})",
                fault.other_ways,
                if fault.other_ways == 1 { "way" } else { "ways" }
            )
        } else {
            String::new()
        };
        println!(
            "fault {}: {}{at} in test {}, seed {}{more}",
            fault.kind.name(),
            fault.title,
            quoted(&fault.test_name),
            fault.seed
        );
        for (i, step) in fault.steps.iter().enumerate() {
            let spot = step
                .spot
                .map(|s| format!(" ({})", plan.format_spot(s)))
                .unwrap_or_default();
            println!("  {}. {}{spot}", i + 1, step.text);
        }
        if !fault.detail.is_empty() {
            for line in fault.detail.lines() {
                println!("  {line}");
            }
        }
        if let Some(replay) = &fault.replay_path {
            println!("  Replay: drip replay {replay} {}", options.file);
        }
        println!();
    }
    let prefix = if stopped_early {
        format!(
            "stopped by time after {} of {} runs of {}",
            stats.runs,
            total_jobs,
            count(plan.tests.len(), "test")
        )
    } else {
        format!(
            "{} of {}",
            count(stats.runs, "run"),
            count(plan.tests.len(), "test")
        )
    };
    let found = match faults.len() {
        0 => "no faults".to_string(),
        n => count(n, "fault"),
    };
    println!(
        "{prefix} (seed {}, {}): {found}",
        options.seed,
        stats.summary()
    );
}

fn format_json(
    plan: &Plan,
    faults: &[Fault],
    stats: &Stats,
    options: &Options,
    total_jobs: usize,
    stopped_early: bool,
) -> String {
    let items = faults.iter().map(|f| {
        let (file, line) = f
            .spot
            .and_then(|s| {
                let (path, text) = plan.lines.files().get(s.file)?;
                let (l, _) = place(text, s.span.start);
                Some((path.as_str(), l))
            })
            .unzip();
        let steps = f.steps.iter().map(|s| json::text(&s.text));
        format!(
            "{{\"kind\":{},\"title\":{},\"test\":{},\"seed\":{},\"file\":{},\"line\":{},\"other_ways\":{},\"replay\":{},\"steps\":{}}}",
            json::text(f.kind.name()),
            json::text(&f.title),
            json::text(&f.test_name),
            f.seed,
            json::or_null(file),
            line.map_or("null".into(), |l| l.to_string()),
            f.other_ways,
            json::or_null(f.replay_path.as_deref()),
            json::list(steps),
        )
    });
    format!(
        "{{\"ok\":{},\"seed\":{},\"runs\":{},\"planned\":{},\"stopped_by_time\":{},\"finished\":{},\"faults\":{}}}",
        faults.is_empty(),
        options.seed,
        stats.runs,
        total_jobs,
        stopped_early,
        stats.finished,
        json::list(items),
    )
}
