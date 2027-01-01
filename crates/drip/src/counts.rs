//! `drip counts`: reads the counts part's JSON and writes the report people know.
use crate::cli;
use crate::paint;
use crate::release::{Kept, Result, folder_of, one, say};
use crate::server::Server;
use drip_server_core::Json::{self, *};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::Write as _;

const NOTE: &str = "These are reporting phones, not people. Some send no id. Ids can change, and larger counts are estimates (typical error 1.6%). Messages may arrive late, be lost, repeated or forged. A cut is an early exit of unknown cause. A memory stop ends an event. Bands cover sampled VM heap during startup, not total phone memory. Only the most frequent bug places fit.";

pub fn command(asked: cli::Counts) -> bool {
    paint::json_mode(asked.json);
    let result = run(&asked);
    if asked.json {
        return match result {
            Ok(body) => {
                let mut out = std::io::stdout().lock();
                let _ = out.write_all(body.as_bytes());
                if !body.ends_with('\n') {
                    let _ = out.write_all(b"\n");
                }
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

fn run(asked: &cli::Counts) -> Result<String> {
    let project = folder_of(&asked.app.file);
    let kept = Kept::read(&project.join("release"))?;
    let app = kept
        .builds
        .iter()
        .map(|it| &it.app.list)
        .chain(&kept.sent)
        .map(|it| it.app.clone())
        .next()
        .ok_or_else(|| {
            one(
                "Nothing was released here yet\n  Fix: `drip sync` gets what others have released"
                    .into(),
            )
        })?;
    let server = Server::of(&project, &app)?.ok_or_else(|| {
        one("No server is named\n  Fix: write `server https://..` with the address of your server into the file `release/settings`".into())
    })?;
    let body = server.counts_json()?;
    if asked.json {
        return Ok(body);
    }
    text(&body).map_err(one)
}

fn unreadable() -> String {
    "The server sent an unreadable counts report".into()
}

fn field<'a>(value: &'a Json, key: &str) -> Option<&'a Json> {
    match value {
        Json::Object(fields) => fields.get(key),
        _ => None,
    }
}

fn string(value: &Json, key: &str) -> Option<String> {
    match field(value, key)? {
        Text(text) => Some(text.clone()),
        _ => None,
    }
}

fn number(value: &Json, key: &str) -> Option<u64> {
    match field(value, key)? {
        Number(n) => Some(*n),
        _ => None,
    }
}

fn boolean(value: &Json, key: &str) -> Option<bool> {
    match field(value, key)? {
        Bool(b) => Some(*b),
        _ => None,
    }
}

fn array<'a>(value: &'a Json, key: &str) -> Option<&'a [Json]> {
    match field(value, key)? {
        Array(items) => Some(items),
        _ => None,
    }
}

fn first_five(value: &Json) -> Option<[u64; 5]> {
    let peaks = field(value, "peaks")?;
    Some([
        number(peaks, "32")?,
        number(peaks, "64")?,
        number(peaks, "96")?,
        number(peaks, "128")?,
        number(peaks, "more")?,
    ])
}

#[derive(Default, Clone)]
struct Totals {
    starts: u64,
    bad: u64,
    bug_starts: u64,
    crashes: u64,
    late: u64,
    cut: u64,
    undone: u64,
    keystore: u64,
    random: u64,
    own: u64,
    warnings: u64,
    stops: u64,
    lowered: u64,
    peaks: [u64; 5],
    bugs: BTreeMap<String, u64>,
}

impl Totals {
    fn add(&mut self, other: &Totals) {
        self.starts += other.starts;
        self.bad += other.bad;
        self.bug_starts += other.bug_starts;
        self.crashes += other.crashes;
        self.late += other.late;
        self.cut += other.cut;
        self.undone += other.undone;
        self.keystore += other.keystore;
        self.random += other.random;
        self.own += other.own;
        self.warnings += other.warnings;
        self.stops += other.stops;
        self.lowered += other.lowered;
        for (a, b) in self.peaks.iter_mut().zip(other.peaks) {
            *a += b;
        }
        for (place, count) in &other.bugs {
            *self.bugs.entry(place.clone()).or_default() += count;
        }
    }
}

fn row(value: &Json) -> Option<(String, u64, String, Totals)> {
    let day = string(value, "day")?;
    let release = number(value, "release")?;
    let channel = string(value, "channel")?;
    let sources = field(value, "id_sources")?;
    let memory = field(value, "memory")?;
    let mut bugs = BTreeMap::new();
    for bug in array(value, "bugs")? {
        let place = string(bug, "place")?;
        let starts = number(bug, "starts")?;
        *bugs.entry(place).or_default() += starts;
    }
    let totals = Totals {
        starts: number(value, "starts")?,
        bad: number(value, "bad_starts")?,
        bug_starts: number(value, "bug_starts")?,
        crashes: number(value, "crashes")?,
        late: number(value, "late_crashes")?,
        cut: number(value, "cut")?,
        undone: number(value, "undone")?,
        keystore: number(sources, "keystore")?,
        random: number(sources, "random")?,
        own: number(sources, "own")?,
        warnings: number(memory, "warnings")?,
        stops: number(memory, "stops")?,
        lowered: number(memory, "lowered")?,
        peaks: first_five(memory)?,
        bugs,
    };
    Some((day, release, channel, totals))
}

#[derive(Default, Clone)]
struct PhoneDay {
    day: String,
    release: u64,
    phones: u64,
    estimated: bool,
}

struct Period {
    phones: u64,
    estimated: bool,
    starts: u64,
}

struct ReleasePhones {
    phones: u64,
    estimated: bool,
    recent: u64,
    recent_estimated: bool,
    share: u64,
}

struct Report {
    rows: Vec<(String, u64, String, Totals)>,
    damaged: Vec<String>,
    phones_by_day: Vec<PhoneDay>,
    days: BTreeMap<String, Period>,
    months: BTreeMap<String, Period>,
    releases: BTreeMap<u64, ReleasePhones>,
}

impl Report {
    fn read(value: &Json) -> Option<Self> {
        let damaged = array(value, "damaged_days")?
            .iter()
            .map(|it| match it {
                Text(s) => Some(s.clone()),
                _ => None,
            })
            .collect::<Option<Vec<_>>>()?;
        let mut rows = Vec::new();
        for item in array(value, "counts")? {
            rows.push(row(item)?);
        }
        let mut phones_by_day = Vec::new();
        for item in array(value, "phones_by_day")? {
            phones_by_day.push(PhoneDay {
                day: string(item, "day")?,
                release: number(item, "release")?,
                phones: number(item, "phones")?,
                estimated: boolean(item, "phones_estimated")?,
            });
        }
        let mut report = Report {
            rows,
            damaged,
            phones_by_day,
            days: BTreeMap::new(),
            months: BTreeMap::new(),
            releases: BTreeMap::new(),
        };
        report.summarize(value)?;
        Some(report)
    }

    fn summarize(&mut self, value: &Json) -> Option<()> {
        let has_summary = field(value, "days").is_some();
        if has_summary {
            for item in array(value, "days")? {
                let day = string(item, "day")?;
                self.days.insert(
                    day,
                    Period {
                        phones: number(item, "phones")?,
                        estimated: boolean(item, "phones_estimated")?,
                        starts: number(item, "starts")?,
                    },
                );
            }
            for item in array(value, "months")? {
                let month = string(item, "month")?;
                self.months.insert(
                    month,
                    Period {
                        phones: number(item, "phones")?,
                        estimated: boolean(item, "phones_estimated")?,
                        starts: number(item, "starts")?,
                    },
                );
            }
            for item in array(value, "releases")? {
                let release = number(item, "release")?;
                self.releases.insert(
                    release,
                    ReleasePhones {
                        phones: number(item, "phones")?,
                        estimated: boolean(item, "phones_estimated")?,
                        recent: number(item, "recent_phones")?,
                        recent_estimated: boolean(item, "recent_phones_estimated")?,
                        share: number(item, "share")?,
                    },
                );
            }
            return Some(());
        }
        // Older reports have only per-day rows, so join what can be joined.
        let mut day_starts: BTreeMap<String, u64> = BTreeMap::new();
        let mut day_phones: BTreeMap<String, (u64, bool)> = BTreeMap::new();
        for (day, _, _, totals) in &self.rows {
            *day_starts.entry(day.clone()).or_default() += totals.starts;
        }
        for item in &self.phones_by_day {
            let entry = day_phones.entry(item.day.clone()).or_insert((0, false));
            entry.0 += item.phones;
            entry.1 |= item.estimated;
        }
        for (day, starts) in &day_starts {
            let (phones, estimated) = day_phones.get(day).copied().unwrap_or((0, false));
            self.days.insert(
                day.clone(),
                Period {
                    phones,
                    estimated,
                    starts: *starts,
                },
            );
            let month = day.chars().take(7).collect::<String>();
            let period = self.months.entry(month).or_insert(Period {
                phones: 0,
                estimated: false,
                starts: 0,
            });
            period.phones += phones;
            period.estimated |= estimated;
            period.starts += starts;
        }
        let newest = day_starts.keys().next_back().cloned();
        let day_total: u64 = newest
            .as_ref()
            .and_then(|day| self.days.get(day))
            .map_or(0, |it| it.phones);
        for release in self.release_totals().into_keys() {
            let mut total = 0;
            let mut estimated = false;
            let mut recent = 0;
            let mut recent_estimated = false;
            for item in self.phones_by_day.iter().filter(|it| it.release == release) {
                total += item.phones;
                estimated |= item.estimated;
                if newest.as_deref() == Some(item.day.as_str()) {
                    recent += item.phones;
                    recent_estimated |= item.estimated;
                }
            }
            let share = if day_total > 0 && recent > 0 {
                ((recent.saturating_mul(100) + day_total / 2) / day_total).min(100)
            } else {
                0
            };
            self.releases.insert(
                release,
                ReleasePhones {
                    phones: total,
                    estimated,
                    recent,
                    recent_estimated,
                    share: share as u64,
                },
            );
        }
        Some(())
    }

    fn release_totals(&self) -> BTreeMap<u64, Totals> {
        let mut all = BTreeMap::new();
        for (_, release, _, totals) in &self.rows {
            all.entry(*release)
                .or_insert_with(Totals::default)
                .add(totals);
        }
        all
    }

    fn warnings(&self, releases: &BTreeMap<u64, Totals>) -> Vec<String> {
        let mut all = vec![];
        if !self.damaged.is_empty() {
            all.push(format!(
                "Days with a damaged file are left out: {}.",
                self.damaged.join(", ")
            ));
        }
        for (&release, now) in releases.iter().rev() {
            let Some((&prev, before)) = releases.range(..release).next_back() else {
                continue;
            };
            for (value, what, was) in [
                (now.warnings, "memory warnings", before.warnings),
                (now.stops, "memory stops", before.stops),
                (now.bad, "bad starts", before.bad),
                (now.crashes, "crashes", before.crashes),
            ] {
                if higher(now.starts, value, before.starts, was) {
                    all.push(format!(
                        "Warning — release {release} has more {what} per start than {prev} ({value} of {} vs {was} of {}).",
                        now.starts, before.starts
                    ));
                }
            }
        }
        all
    }
}

fn higher(a: u64, x: u64, b: u64, y: u64) -> bool {
    let (a, b) = (a as f64, b as f64);
    if a < 200.0 || b < 200.0 || x < 5 {
        return false;
    }
    let p = (x as f64 + y as f64) / (a + b);
    let delta = x as f64 / a - y as f64 / b;
    delta > 3.0 * (p * (1.0 - p) * (1.0 / a + 1.0 / b)).sqrt()
}

fn grouped(n: u64) -> String {
    let text = n.to_string();
    let mut out = String::new();
    for (at, character) in text.chars().enumerate() {
        if at > 0 && (text.len() - at) % 3 == 0 {
            out.push(',');
        }
        out.push(character);
    }
    out
}

fn period_label(period: &Period) -> String {
    if period.phones == 0 {
        return "no phone ids".into();
    }
    let about = if period.estimated { "about " } else { "" };
    let plural = if period.phones == 1 { "" } else { "s" };
    format!("{about}{} phone{plural}", grouped(period.phones))
}

fn release_label(phones: &ReleasePhones) -> String {
    if phones.phones == 0 {
        return "no phone ids".into();
    }
    if phones.recent == 0 {
        let about = if phones.estimated { "about " } else { "" };
        return format!(
            "0 phones on the last day ({about}{} in all)",
            grouped(phones.phones)
        );
    }
    let about = if phones.recent_estimated || phones.estimated {
        "about "
    } else {
        ""
    };
    let plural = if phones.recent == 1 { "" } else { "s" };
    format!(
        "{about}{} phone{plural} on the last day ({}%, {} in all)",
        grouped(phones.recent),
        phones.share,
        grouped(phones.phones)
    )
}

fn text(body: &str) -> std::result::Result<String, String> {
    let value = Json::response(body.as_bytes()).ok_or_else(unreadable)?;
    let report = Report::read(&value).ok_or_else(unreadable)?;
    let releases = report.release_totals();
    let mut out = String::new();
    for warning in report.warnings(&releases) {
        let _ = writeln!(out, "{warning}");
    }
    for (title, periods) in [("Days", &report.days), ("Months", &report.months)] {
        let _ = writeln!(out, "{title} (UTC)");
        for (date, period) in periods.iter().rev() {
            let _ = writeln!(
                out,
                "{date}: {}, {} starts",
                period_label(period),
                grouped(period.starts)
            );
        }
    }
    if report.days.is_empty() {
        out.push_str("No counts yet.\n");
    }
    for (&release, totals) in releases.iter().rev() {
        let phones = report
            .releases
            .get(&release)
            .map(release_label)
            .unwrap_or_else(|| "no phone ids".into());
        let _ = writeln!(out, "Release {release}\n  {phones}");
        let sources = if totals.own > 0 {
            format!(", {} own", totals.own)
        } else {
            String::new()
        };
        let cells = [
            format!("{} starts", grouped(totals.starts)),
            format!(
                "{} bad, {} with bugs, {} crashes, {} late crashes, {} cut, {} undone",
                totals.bad,
                totals.bug_starts,
                totals.crashes,
                totals.late,
                totals.cut,
                totals.undone
            ),
            format!(
                "{} of {} starts over the warning, {} stopped, {} lowered",
                grouped(totals.warnings),
                grouped(totals.starts),
                grouped(totals.stops),
                grouped(totals.lowered)
            ),
            format!(
                "Peak bands (MB) under 32 / 64 / 96 / 128 / higher — {} / {} / {} / {} / {}",
                totals.peaks[0], totals.peaks[1], totals.peaks[2], totals.peaks[3], totals.peaks[4]
            ),
            format!(
                "Id sources — {} keystore, {} random{sources}",
                totals.keystore, totals.random
            ),
        ];
        for cell in cells {
            let _ = writeln!(out, "  {cell}");
        }
        let mut bugs: Vec<_> = totals.bugs.iter().collect();
        bugs.sort_by(|a, b| b.1.cmp(a.1).then_with(|| a.0.cmp(b.0)));
        for (place, count) in bugs {
            let _ = writeln!(out, "  {count} starts — drip bug app.lines \"{place}\"");
        }
    }
    let _ = writeln!(out, "{NOTE}");
    Ok(out)
}
