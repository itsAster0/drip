//! Settings for `drip sim`, read from `sim.txt` next to the app. CLI flags override any setting here.

use super::trace::{ALL_CHECKS, ALL_FAULTS, FaultKind, Perturb};
use crate::app::App;
use std::path::Path;
use std::time::Duration;

pub const DEFAULT_RUNS: usize = 200;
pub const DEFAULT_TIME: Duration = Duration::from_secs(10);
pub const DEFAULT_STEPS: usize = 40;
pub const DEFAULT_SEED: u64 = 1;

pub struct Settings {
    pub runs: usize,
    pub time: Option<Duration>,
    pub steps: usize,
    pub faults: Vec<Perturb>,
    pub checks: Vec<FaultKind>,
    pub tests: Vec<String>,
    pub seed: u64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            runs: DEFAULT_RUNS,
            time: Some(DEFAULT_TIME),
            steps: DEFAULT_STEPS,
            faults: ALL_FAULTS.to_vec(),
            checks: ALL_CHECKS.to_vec(),
            tests: vec![],
            seed: DEFAULT_SEED,
        }
    }
}

pub fn read(app: &App) -> Result<Settings, String> {
    let mut settings = Settings::default();
    let path = Path::new(&app.files[0].path).with_file_name("sim.txt");
    if let Ok(text) = std::fs::read_to_string(&path) {
        for (number, raw) in (1..).zip(text.lines()) {
            let line = strip_comment(raw).trim();
            if !line.is_empty() {
                apply_line(&mut settings, line)
                    .map_err(|why| format!("{}:{number}: {why}", path.display()))?;
            }
        }
    }
    Ok(settings)
}

/// Parses `0` / `0s` / `0ms` as `Some(None)` (no time limit), or a positive duration (`500ms`, `10s`, `2m`).
pub fn parse_duration(raw: &str) -> Option<Option<Duration>> {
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

fn strip_comment(line: &str) -> &str {
    let mut in_quotes = false;
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => in_quotes = !in_quotes,
            b'/' if !in_quotes && bytes.get(i + 1) == Some(&b'/') => return &line[..i],
            _ => {}
        }
        i += 1;
    }
    line
}

fn apply_line(settings: &mut Settings, line: &str) -> Result<(), String> {
    let (name, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
    let rest = rest.trim();
    let words: Vec<&str> = rest
        .split(',')
        .map(str::trim)
        .filter(|it| !it.is_empty())
        .collect();
    match name {
        "runs" => {
            let n: usize = rest
                .parse()
                .ok()
                .filter(|&n| n > 0)
                .ok_or("`runs` is a whole number greater than 0")?;
            settings.runs = n;
        }
        "time" => {
            settings.time = parse_duration(rest)
                .ok_or("`time` is a duration such as `10s`, `500ms`, or `0`")?;
        }
        "steps" => {
            let n: usize = rest
                .parse()
                .ok()
                .filter(|&n| n > 0)
                .ok_or("`steps` is a whole number greater than 0")?;
            settings.steps = n;
        }
        "seed" => {
            settings.seed = rest.parse().map_err(|_| "`seed` is a whole number")?;
        }
        "faults" => {
            let mut parsed = vec![];
            for word in &words {
                let Some(f) = ALL_FAULTS.iter().copied().find(|it| it.name() == *word) else {
                    let all: Vec<&str> = ALL_FAULTS.iter().map(|it| it.name()).collect();
                    return Err(format!("`faults` are some of {}", all.join(", ")));
                };
                if !parsed.contains(&f) {
                    parsed.push(f);
                }
            }
            settings.faults = parsed;
        }
        "checks" => {
            let mut parsed = vec![];
            for word in &words {
                let Some(c) = ALL_CHECKS.iter().copied().find(|it| it.name() == *word) else {
                    let all: Vec<&str> = ALL_CHECKS.iter().map(|it| it.name()).collect();
                    return Err(format!("`checks` are some of {}", all.join(", ")));
                };
                if !parsed.contains(&c) {
                    parsed.push(c);
                }
            }
            settings.checks = parsed;
        }
        "tests" => {
            let mut names = vec![];
            for word in &words {
                let trimmed = word
                    .strip_prefix('"')
                    .and_then(|s| s.strip_suffix('"'))
                    .unwrap_or(word);
                if trimmed.is_empty() {
                    return Err("`tests` needs names such as `\"basket\", \"checkout\"`".into());
                }
                names.push(trimmed.to_string());
            }
            if names.is_empty() {
                return Err("`tests` needs at least one name".into());
            }
            settings.tests = names;
        }
        _ => {
            return Err(format!(
                "`{name}` isn't a setting. There are runs, time, steps, faults, checks, tests and seed"
            ));
        }
    }
    Ok(())
}
