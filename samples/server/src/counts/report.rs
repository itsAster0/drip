//! Joining days into a report, and the JSON that a developer's login may read.
use super::*;
use std::fmt::Write;
use std::io;

#[derive(Default, Clone)]
pub(super) struct Entry {
    pub totals: Totals,
    pub undone: u64,
    pub people: Sketch,
}

#[derive(Default, Clone, Debug)]
pub(crate) struct Starts {
    pub bad: u64,
    pub all: u64,
    pub phones: Option<u64>,
}

#[derive(Default)]
pub(crate) struct Report {
    pub(super) entries: BTreeMap<(String, u64, String), Entry>,
    pub damaged: Vec<String>,
    releases: BTreeMap<u64, Totals>,
    people: BTreeMap<u64, Sketch>,
    bad_people: BTreeMap<u64, Sketch>,
    undone: BTreeMap<u64, u64>,
}

fn text(out: &mut String, value: &str) {
    out.push('"');
    for character in value.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            character if character < ' ' => {
                let _ = write!(out, "\\u{:04x}", character as u32);
            }
            character => out.push(character),
        }
    }
    out.push('"');
}

#[derive(Clone, Debug)]
pub(crate) struct CountRow {
    pub day: String,
    pub release: u64,
    pub channel: String,
    pub starts: u64,
    pub bad_starts: u64,
    pub bug_starts: u64,
    pub crashes: u64,
    pub late_crashes: u64,
    pub cut: u64,
    pub undone: u64,
    pub id_sources: [u64; 3],
    pub bugs: Vec<(String, u64)>,
    pub memory_warnings: u64,
    pub memory_stops: u64,
    pub memory_lowered: u64,
    pub memory_peaks: [u64; 5],
    pub phones: u64,
    pub phones_estimated: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct PhoneRow {
    pub day: String,
    pub release: u64,
    pub phones: u64,
    pub phones_estimated: bool,
}

impl Report {
    /// The rows and phone counts this login may see, for a page.
    pub(crate) fn view(&self, allowed: impl Fn(&str) -> bool) -> (Vec<CountRow>, Vec<PhoneRow>) {
        let mut rows = vec![];
        let mut day_people: BTreeMap<(String, u64), Sketch> = BTreeMap::new();
        for ((date, release, channel), entry) in &self.entries {
            if !allowed(channel) {
                continue;
            }
            let n = &entry.totals.n;
            let mut bugs: Vec<_> = entry
                .totals
                .bugs
                .iter()
                .map(|(place, count)| (place.clone(), *count))
                .collect();
            bugs.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            rows.push(CountRow {
                day: date.clone(),
                release: *release,
                channel: channel.clone(),
                starts: n[STARTS],
                bad_starts: n[BAD],
                bug_starts: n[BUGS],
                crashes: n[CRASH],
                late_crashes: n[LATE_CRASH],
                cut: n[CUT],
                undone: entry.undone,
                id_sources: [n[KEYSTORE], n[RANDOM], n[OWN]],
                bugs,
                memory_warnings: n[WARN],
                memory_stops: n[OVER],
                memory_lowered: n[LOWER],
                memory_peaks: [n[PEAK], n[PEAK + 1], n[PEAK + 2], n[PEAK + 3], n[PEAK + 4]],
                phones: entry.people.count(),
                phones_estimated: matches!(entry.people, Sketch::Large(_)),
            });
            let key = (date.clone(), *release);
            day_people.entry(key).or_default().join(&entry.people);
        }
        let phones = day_people
            .into_iter()
            .filter_map(|((day, release), sketch)| {
                let phones = sketch.count();
                (phones > 0).then_some(PhoneRow {
                    day,
                    release,
                    phones,
                    phones_estimated: matches!(sketch, Sketch::Large(_)),
                })
            })
            .collect();
        (rows, phones)
    }

    pub(super) fn add(&mut self, date: &str, day: &Day) {
        for ((release, _build, channel), totals) in &day.rows {
            let entry = self
                .entries
                .entry((date.into(), *release, channel.clone()))
                .or_default();
            entry.totals.join(totals);
            self.releases.entry(*release).or_default().join(totals);
        }
        for ((release, channel), sketch) in &day.people {
            let entry = self
                .entries
                .entry((date.into(), *release, channel.clone()))
                .or_default();
            entry.people.join(sketch);
            self.people.entry(*release).or_default().join(sketch);
        }
        for ((release, _channel), sketch) in &day.bad_people {
            self.bad_people.entry(*release).or_default().join(sketch);
        }
        for ((release, channel), &n) in &day.undone {
            let entry = self
                .entries
                .entry((date.into(), *release, channel.clone()))
                .or_default();
            entry.undone = entry.undone.saturating_add(n);
            let total = self.undone.entry(*release).or_default();
            *total = total.saturating_add(n);
            self.releases.entry(*release).or_default();
        }
    }

    /// Starts of a release in all channels, as far as phones have told.
    pub(crate) fn starts(&self, release: u64) -> Starts {
        let n = self.releases.get(&release).map(|it| &it.n);
        let (all, bad, ids) = n.map_or((0, 0, 0), |n| {
            (
                n[STARTS],
                n[BAD].saturating_add(n[LATE_CRASH]),
                n[KEYSTORE] + n[RANDOM] + n[OWN],
            )
        });
        let bad = bad.max(self.undone.get(&release).copied().unwrap_or(0));
        let phones = self.bad_people.get(&release).map(Sketch::count);
        Starts {
            bad,
            all: all.max(bad),
            phones: phones.or((ids > 0).then_some(0)),
        }
    }

    /// JSON filtered to the channels this login may see.
    pub(crate) fn json(&self, app: &str, allowed: impl Fn(&str) -> bool) -> Vec<u8> {
        struct Union {
            people: Sketch,
            starts: u64,
        }
        let mut days: BTreeMap<String, Union> = BTreeMap::new();
        let mut months: BTreeMap<String, Union> = BTreeMap::new();
        let mut recent_day: Option<String> = None;
        for (date, _, channel) in self.entries.keys() {
            if allowed(channel)
                && recent_day
                    .as_deref()
                    .is_none_or(|last| date.as_str() > last)
            {
                recent_day = Some(date.clone());
            }
        }
        let mut recent: BTreeMap<u64, Sketch> = BTreeMap::new();
        let mut releases: BTreeMap<u64, Sketch> = BTreeMap::new();
        for ((date, release, channel), entry) in &self.entries {
            if !allowed(channel) {
                continue;
            }
            let day = days.entry(date.clone()).or_insert_with(|| Union {
                people: Sketch::default(),
                starts: 0,
            });
            day.people.join(&entry.people);
            day.starts = day.starts.saturating_add(entry.totals.n[STARTS]);
            let month = months
                .entry(date[..7].to_string())
                .or_insert_with(|| Union {
                    people: Sketch::default(),
                    starts: 0,
                });
            month.people.join(&entry.people);
            month.starts = month.starts.saturating_add(entry.totals.n[STARTS]);
            let total = releases.entry(*release).or_default();
            total.join(&entry.people);
            if recent_day.as_deref() == Some(date.as_str()) {
                recent.entry(*release).or_default().join(&entry.people);
            }
        }
        let recent_total = recent_day
            .as_ref()
            .and_then(|day| days.get(day))
            .map_or(0, |it| it.people.count());
        let mut out = String::new();
        out.push_str("{\"app\":");
        text(&mut out, app);
        out.push_str(",\"damaged_days\":[");
        for (at, day) in self.damaged.iter().enumerate() {
            if at > 0 {
                out.push(',');
            }
            text(&mut out, day);
        }
        out.push_str("],\"counts\":[");
        let mut first = true;
        let mut day_people: BTreeMap<(String, u64), Sketch> = BTreeMap::new();
        for ((date, release, channel), entry) in &self.entries {
            if !allowed(channel) {
                continue;
            }
            if !first {
                out.push(',');
            }
            first = false;
            let n = &entry.totals.n;
            out.push_str("{\"day\":");
            text(&mut out, date);
            let _ = write!(out, ",\"release\":{release},\"channel\":");
            text(&mut out, channel);
            let _ = write!(
                out,
                ",\"starts\":{},\"bad_starts\":{},\"bug_starts\":{},\"crashes\":{},\"late_crashes\":{},\"cut\":{},\"undone\":{}",
                n[STARTS], n[BAD], n[BUGS], n[CRASH], n[LATE_CRASH], n[CUT], entry.undone
            );
            let _ = write!(
                out,
                ",\"id_sources\":{{\"keystore\":{},\"random\":{},\"own\":{}}}",
                n[KEYSTORE], n[RANDOM], n[OWN]
            );
            out.push_str(",\"bugs\":[");
            let mut bugs: Vec<_> = entry.totals.bugs.iter().collect();
            bugs.sort_by(|a, b| b.1.cmp(a.1).then_with(|| a.0.cmp(b.0)));
            for (at, (place, count)) in bugs.into_iter().enumerate() {
                if at > 0 {
                    out.push(',');
                }
                out.push_str("{\"place\":");
                text(&mut out, place);
                let _ = write!(out, ",\"starts\":{count}}}");
            }
            out.push_str("],\"memory\":{");
            let _ = write!(
                out,
                "\"warnings\":{},\"stops\":{},\"lowered\":{},\"peaks\":{{",
                n[WARN], n[OVER], n[LOWER]
            );
            let _ = write!(
                out,
                "\"32\":{},\"64\":{},\"96\":{},\"128\":{},\"more\":{}",
                n[PEAK],
                n[PEAK + 1],
                n[PEAK + 2],
                n[PEAK + 3],
                n[PEAK + 4]
            );
            out.push_str("}}");
            let phones = entry.people.count();
            let _ = write!(
                out,
                ",\"phones\":{phones},\"phones_estimated\":{}",
                matches!(entry.people, Sketch::Large(_))
            );
            out.push('}');
            let key = (date.clone(), *release);
            let all = day_people.entry(key).or_default();
            all.join(&entry.people);
        }
        out.push_str("],\"phones_by_day\":[");
        let mut first = true;
        for ((date, release), sketch) in &day_people {
            let phones = sketch.count();
            if phones == 0 {
                continue;
            }
            if !first {
                out.push(',');
            }
            first = false;
            out.push_str("{\"day\":");
            text(&mut out, date);
            let _ = write!(
                out,
                ",\"release\":{release},\"phones\":{phones},\"phones_estimated\":{}",
                matches!(sketch, Sketch::Large(_))
            );
            out.push('}');
        }
        out.push_str("],\"days\":[");
        for (at, (day, union)) in days.iter().enumerate() {
            if at > 0 {
                out.push(',');
            }
            out.push_str("{\"day\":");
            text(&mut out, day);
            let _ = write!(
                out,
                ",\"phones\":{},\"phones_estimated\":{},\"starts\":{}}}",
                union.people.count(),
                matches!(union.people, Sketch::Large(_)),
                union.starts
            );
        }
        out.push_str("],\"months\":[");
        for (at, (month, union)) in months.iter().enumerate() {
            if at > 0 {
                out.push(',');
            }
            out.push_str("{\"month\":");
            text(&mut out, month);
            let _ = write!(
                out,
                ",\"phones\":{},\"phones_estimated\":{},\"starts\":{}}}",
                union.people.count(),
                matches!(union.people, Sketch::Large(_)),
                union.starts
            );
        }
        out.push_str("],\"releases\":[");
        for (at, (release, sketch)) in releases.iter().enumerate() {
            if at > 0 {
                out.push(',');
            }
            let total = sketch.count();
            let recent_sketch = recent.get(release);
            let recent_count = recent_sketch.map_or(0, Sketch::count);
            let share = if recent_total > 0 && recent_count > 0 {
                ((recent_count.saturating_mul(100) + recent_total / 2) / recent_total).min(100)
            } else {
                0
            };
            let _ = write!(
                out,
                "{{\"release\":{release},\"phones\":{total},\"phones_estimated\":{},\"recent_phones\":{recent_count},\"recent_phones_estimated\":{},\"share\":{share}}}",
                matches!(sketch, Sketch::Large(_)),
                recent_sketch.is_some_and(|it| matches!(it, Sketch::Large(_)))
            );
        }
        out.push_str("]}");
        out.into_bytes()
    }
}

impl Counts {
    /// Joins the days kept for an app. A day with a damaged file is left out and named.
    pub(crate) fn report(&self, app: &str, now: u64, oldest: u64) -> io::Result<Report> {
        let today = now / DAY;
        let mut report = Report::default();
        let writes = self.writes.lock().unwrap_or_else(|e| e.into_inner());
        if !writes.pending.is_empty() {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        let mut local: BTreeMap<u64, Day> = self
            .live
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .days
            .iter()
            .filter(|((a, d), _)| a == app && *d >= oldest)
            .map(|((_, day), value)| (*day, value.clone()))
            .collect();
        drop(writes);
        let mut listed: BTreeMap<u64, Vec<String>> = BTreeMap::new();
        for folder in self.own.list(app)? {
            let Some(day) = date(&folder) else {
                continue;
            };
            if (oldest..=today + 1).contains(&day) {
                listed.insert(day, self.own.list(&format!("{app}/{folder}"))?);
            }
        }
        for (day, mut names) in listed {
            let date = stamp(day);
            names.sort();
            let path = format!("{app}/{date}");
            let read = || disk::listed(&self.own, &path, &names);
            let mut data = match self.seen.day(app, day, &names, read) {
                Err(error) if error.kind() == ErrorKind::InvalidData => {
                    local.remove(&day);
                    report.damaged.push(date);
                    continue;
                }
                read => read?,
            };
            if let Some(delta) = local.remove(&day) {
                data.join(&delta)
            }
            if !data.rows.is_empty() || !data.undone.is_empty() {
                report.add(&date, &data)
            }
        }
        for (day, data) in local {
            report.add(&stamp(day), &data)
        }
        Ok(report)
    }
}
