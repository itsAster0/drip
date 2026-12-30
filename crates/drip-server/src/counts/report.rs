use super::*;
use std::fmt::Write;
use std::io;

#[derive(Default)]
pub(crate) struct Report {
    pub days: BTreeMap<String, Period>,
    pub months: BTreeMap<String, Period>,
    releases: BTreeMap<u64, Totals>,
    bad_people: BTreeMap<u64, Sketch>,
    undone: BTreeMap<u64, u64>,
    truncated: bool,
    /// Days with a file that can't be read.
    pub(super) damaged: Vec<String>,
}

/// The starts of a release in all channels, as far as phones have told.
#[derive(Default, Debug)]
pub(crate) struct Starts {
    pub bad: u64,
    pub all: u64,
    /// How many phones had a bad one. `None` when they send no ids.
    pub phones: Option<u64>,
}

#[derive(Default)]
pub(crate) struct Period {
    people: Sketch,
    pub starts: u64,
}

impl Period {
    pub fn phones(&self) -> u64 {
        self.people.count()
    }

    pub fn label(&self) -> String {
        let n = self.phones();
        if n == 0 {
            return "no phone ids".into();
        }
        let about = if matches!(self.people, Sketch::Large(_)) {
            "about "
        } else {
            ""
        };
        let plural = if n == 1 { "" } else { "s" };
        format!("{about}{} phone{plural}", grouped(n))
    }
}

pub(crate) const NOTE: &str = "These are reporting phones, not people. Some send no id. Ids can change, and larger counts are estimates (typical error 1.6%). Messages may arrive late, be lost, repeated or forged. A cut is an early exit of unknown cause. A memory stop ends an event. Bands cover sampled VM heap during startup, not total phone memory. Only the most frequent bug places fit.";

fn grouped(n: u64) -> String {
    let mut text = n.to_string();
    for i in (1..text.len()).rev().skip(2).step_by(3) {
        text.insert(i, ',')
    }
    text
}

fn higher(now: &Totals, before: &Totals, field: usize) -> bool {
    let (a, b) = (now.n[STARTS] as f64, before.n[STARTS] as f64);
    if a < 200.0 || b < 200.0 || now.n[field] < 5 {
        return false;
    }
    let p = (now.n[field] as f64 + before.n[field] as f64) / (a + b);
    let delta = now.n[field] as f64 / a - before.n[field] as f64 / b;
    delta > 3.0 * (p * (1.0 - p) * (1.0 / a + 1.0 / b)).sqrt()
}

impl Report {
    pub(super) fn add(&mut self, date: &str, day: &Day) {
        let month = self.months.entry(date[..7].into()).or_default();
        let daily = self.days.entry(date.into()).or_default();
        for sketch in day.people.values() {
            daily.people.join(sketch);
            month.people.join(sketch);
        }
        for ((release, build, _), t) in &day.rows {
            daily.starts = daily.starts.saturating_add(t.n[STARTS]);
            month.starts = month.starts.saturating_add(t.n[STARTS]);
            let mut row = t.clone();
            let lines = if build.is_empty() {
                "app.lines".into()
            } else {
                format!("release/sent/{release}-{build}.lines")
            };
            row.bugs = row
                .bugs
                .into_iter()
                .map(|(name, n)| (format!("drip bug {lines} \"{name}\""), n))
                .collect();
            self.releases.entry(*release).or_default().join(&row);
        }
        for (&release, sketch) in &day.bad_people {
            self.bad_people.entry(release).or_default().join(sketch);
        }
        for (&release, &n) in &day.undone {
            let count = self.undone.entry(release).or_default();
            *count = count.saturating_add(n);
            self.releases.entry(release).or_default();
        }
        // Files can name a different set of releases every day. Bound the bug
        // commands in memory and in the reply, keeping all days in the chart.
        while self.releases.len() > 1024 {
            if let Some((r, _)) = self.releases.pop_first() {
                self.undone.remove(&r);
                self.bad_people.remove(&r);
                self.truncated = true;
            }
        }
    }

    pub fn starts(&self, release: u64) -> Starts {
        let n = self.releases.get(&release).map(|it| it.n);
        let (all, bad, ids) = n.map_or((0, 0, 0), |n| {
            (
                n[STARTS],
                n[BAD].saturating_add(n[LATE_CRASH]),
                n[KEYSTORE] + n[RANDOM],
            )
        });
        // Each phone that undid it had a bad start, and may have said only one of the two.
        let bad = bad.max(self.undone.get(&release).copied().unwrap_or(0));
        let phones = self.bad_people.get(&release).map(Sketch::count);
        Starts {
            bad,
            all: all.max(bad),
            phones: phones.or((ids > 0).then_some(0)),
        }
    }

    pub fn warnings(&self) -> Vec<String> {
        let mut warnings = vec![];
        if self.truncated {
            warnings.push("Only the newest 1,024 releases are shown. Day and month totals include all releases.".into());
        }
        if !self.damaged.is_empty() {
            let days = self.damaged.join(", ");
            warnings.push(format!("Days with a damaged file are left out: {days}."));
        }
        for (&r, now) in self.releases.iter().rev() {
            let Some((&prev, before)) = self.releases.range(..r).next_back() else {
                continue;
            };
            for (field, what) in [
                (WARN, "memory warnings"),
                (OVER, "memory stops"),
                (BAD, "bad starts"),
                (CRASH, "crashes"),
            ] {
                if higher(now, before, field) {
                    warnings.push(format!("Warning — release {r} has more {what} per start than {prev} ({} of {} vs {} of {}).",now.n[field],now.n[STARTS],before.n[field],before.n[STARTS]));
                }
            }
        }
        warnings
    }

    pub fn rows(&self) -> impl Iterator<Item = (u64, Vec<String>, Vec<(String, u64)>)> + '_ {
        self.releases.iter().rev().map(|(&r, t)| {
            let n = &t.n;
            let mut bugs: Vec<_> = t.bugs.iter().map(|(k, v)| (k.clone(), *v)).collect();
            bugs.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
            let mut cells = vec![
                format!("{} starts", grouped(n[STARTS])),
                format!(
                    "{} bad, {} with bugs, {} crashes, {} late crashes, {} cut, {} undone",
                    n[BAD],
                    n[BUGS],
                    n[CRASH],
                    n[LATE_CRASH],
                    n[CUT],
                    self.undone.get(&r).copied().unwrap_or(0)
                ),
                format!(
                    "{} of {} starts over the warning, {} stopped, {} lowered",
                    grouped(n[WARN]),
                    grouped(n[STARTS]),
                    grouped(n[OVER]),
                    grouped(n[LOWER])
                ),
                format!(
                    "Peak bands (MB) under 32 / 64 / 96 / 128 / higher — {} / {} / {} / {} / {}",
                    n[PEAK],
                    n[PEAK + 1],
                    n[PEAK + 2],
                    n[PEAK + 3],
                    n[PEAK + 4]
                ),
                format!(
                    "Id sources — {} keystore, {} random",
                    n[KEYSTORE], n[RANDOM]
                ),
            ];
            if n[OTHER] > 0 {
                cells.push(format!("{} other bug reports", n[OTHER]))
            }
            (r, cells, bugs)
        })
    }

    pub fn text(&self) -> String {
        let mut out = String::new();
        for warning in self.warnings() {
            let _ = writeln!(out, "{warning}");
        }
        for (title, periods) in [("Days", &self.days), ("Months", &self.months)] {
            let _ = writeln!(out, "{title} (UTC)");
            for (date, p) in periods.iter().rev() {
                let _ = writeln!(out, "{date}: {}, {} starts", p.label(), grouped(p.starts));
            }
        }
        if self.days.is_empty() {
            out.push_str("No counts yet.\n")
        }
        for (r, cells, bugs) in self.rows() {
            let _ = writeln!(out, "Release {r}\n  {}", cells.join("\n  "));
            for (command, count) in bugs {
                let _ = writeln!(out, "  {count} starts — {command}");
            }
        }
        let _ = writeln!(out, "{NOTE}");
        out
    }
}

impl Counts {
    pub(crate) fn report(&self, keeper: &Keeper, app: &str, oldest: u64) -> io::Result<Report> {
        let store = &*keeper.store;
        let today = (keeper.now)() / DAY;
        let mut report = Report::default();
        // Snapshot the local delta while a part cannot move from memory to disk.
        // A slow reader never holds the lock needed by phone posts.
        let writes = self.writes.lock().unwrap_or_else(|e| e.into_inner());
        if !writes.pending.is_empty() {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        let mut local: BTreeMap<_, _> = self
            .live
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .days
            .iter()
            .filter(|((a, d), _)| a == app && *d >= oldest)
            .map(|((_, day), v)| (*day, v.clone()))
            .collect();
        let root = format!("counts/{app}");
        let mut listed: BTreeMap<u64, Vec<String>> = BTreeMap::new();
        for path in store.list_deep(&root, 1)? {
            let Some((day, name)) = path
                .strip_prefix(&root)
                .and_then(|s| s.strip_prefix('/'))
                .and_then(|s| s.split_once('/'))
            else {
                continue;
            };
            if let Some(day) = date(day)
                && (oldest..=today + 1).contains(&day)
            {
                listed.entry(day).or_default().push(name.into());
            }
        }
        for (day, mut names) in listed {
            let d = stamp(day);
            names.sort();
            let read = || disk::listed(store, &format!("{root}/{d}"), &names);
            let mut data = match self.seen.day(app, day, &names, read) {
                Err(e) if e.kind() == io::ErrorKind::InvalidData => {
                    local.remove(&day);
                    report.damaged.push(d);
                    continue;
                }
                read => read?,
            };
            if let Some(delta) = local.remove(&day) {
                data.join(&delta)
            }
            if !data.rows.is_empty() || !data.undone.is_empty() {
                report.add(&d, &data)
            }
        }
        for (day, data) in local {
            report.add(&stamp(day), &data)
        }
        Ok(report)
    }
}

impl crate::Server {
    pub(crate) fn count_report(&self, app: &str) -> Result<Report, crate::Stop> {
        self.keeper.book(app)?;
        Ok(self
            .counts
            .report(&self.keeper, app, self.oldest())
            .map_err(crate::Trouble::Disk)?)
    }
}
