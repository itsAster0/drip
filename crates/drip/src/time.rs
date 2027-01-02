//! Moments (`--at`) and the local time zone of a developer's computer. The core has no time
//! zones; this reads the developer's TZif (`/etc/localtime` or `$TZ`) without `unsafe`.

use std::fs;
use std::path::Path;

use drip_release::when;

const MIN_OFFSET: i16 = -12 * 60;
const MAX_OFFSET: i16 = 14 * 60;

/// Default lifetime of a preview channel (`14d`).
pub const DEFAULT_PREVIEW_TTL: u64 = 14 * 86_400;

fn looks_like_offset(token: &str) -> bool {
    token.eq_ignore_ascii_case("utc")
        || token.eq_ignore_ascii_case("z")
        || token.starts_with('+')
        || token.starts_with('-')
}

/// Parses `UTC`, `Z`, `+05:30`, `-05:00`, `+5`, `-04`.
pub fn parse_offset(text: &str) -> Option<i16> {
    if text.eq_ignore_ascii_case("utc") || text.eq_ignore_ascii_case("z") {
        return Some(0);
    }
    let (sign, rest) = match text.as_bytes().first()? {
        b'+' => (1i16, &text[1..]),
        b'-' => (-1i16, &text[1..]),
        _ => return None,
    };
    let (h_str, m_str) = match rest.split_once(':') {
        Some((h, m)) => (h, m),
        None => (rest, "00"),
    };
    if !(1..=2).contains(&h_str.len())
        || m_str.len() != 2
        || !h_str.bytes().all(|b| b.is_ascii_digit())
        || !m_str.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let h: i16 = h_str.parse().ok()?;
    let m: i16 = m_str.parse().ok()?;
    if m >= 60 {
        return None;
    }
    let total = sign * (h * 60 + m);
    (MIN_OFFSET..=MAX_OFFSET).contains(&total).then_some(total)
}

/// `UTC`, `+05:30`, `-05:00`.
pub fn format_utc_offset(minutes: i16) -> String {
    if minutes == 0 {
        return "UTC".into();
    }
    let sign = if minutes > 0 { '+' } else { '-' };
    let abs = minutes.unsigned_abs();
    format!("{sign}{:02}:{:02}", abs / 60, abs % 60)
}

fn days_in_month(year: i32, month: u8) -> u8 {
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if leap {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

pub fn civil_to_unix(year: i32, month: u8, day: u8, hour: u8, minute: u8) -> Option<u64> {
    if !(1970..=2100).contains(&year) || !(1..=12).contains(&month) || hour > 23 || minute > 59 {
        return None;
    }
    let dim = days_in_month(year, month);
    if day < 1 || day > dim {
        return None;
    }
    let y = i64::from(year) - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = (y - era * 400) as u64;
    let m = u64::from(month);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + u64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe as i64 - 719_468;
    if days < 0 {
        return None;
    }
    Some(days as u64 * 86_400 + u64::from(hour) * 3_600 + u64::from(minute) * 60)
}

pub fn format_offset(utc: u64, offset_min: i16) -> String {
    if offset_min == 0 {
        return when(utc);
    }
    let shifted = (utc as i64 + i64::from(offset_min) * 60).max(0) as u64;
    let base = when(shifted);
    let base = base.strip_suffix(" UTC").unwrap_or(&base);
    format!("{base} {}", format_utc_offset(offset_min))
}

/// Parses `YYYY-MM-DD HH:MM` (or `YYYY-MM-DDTHH:MM`), with an optional `Z`, `UTC`, `+HH:MM` or `-HH:MM`.
/// Without an explicit offset, uses `zone` (UTC on the dashboard, local computer zone in `drip`).
pub fn parse_moment(text: &str, zone: &LocalZone) -> Result<u64, String> {
    let trimmed = text.trim();
    let wrong = || {
        format!(
            "`{text}` isn't a date and time. Write it as `2026-12-28 09:00` or `2026-12-28 09:00 +05:30`"
        )
    };
    let (date_time, explicit_offset) = split_moment_offset(trimmed).ok_or_else(wrong)?;
    let (date_str, time_str) = date_time
        .split_once(' ')
        .or_else(|| date_time.split_once('T'))
        .ok_or_else(wrong)?;
    let time_str = time_str.trim();
    let mut d = date_str.split('-');
    let (y, mo, da) = (
        d.next().ok_or_else(wrong)?,
        d.next().ok_or_else(wrong)?,
        d.next().ok_or_else(wrong)?,
    );
    if d.next().is_some() || y.len() != 4 || mo.len() != 2 || da.len() != 2 {
        return Err(wrong());
    }
    let mut t = time_str.split(':');
    let (hh, mm) = (t.next().ok_or_else(wrong)?, t.next().ok_or_else(wrong)?);
    if t.next().is_some() || hh.len() != 2 || mm.len() != 2 {
        return Err(wrong());
    }
    let year: i32 = y.parse().map_err(|_| wrong())?;
    let month: u8 = mo.parse().map_err(|_| wrong())?;
    let day: u8 = da.parse().map_err(|_| wrong())?;
    let hour: u8 = hh.parse().map_err(|_| wrong())?;
    let minute: u8 = mm.parse().map_err(|_| wrong())?;
    let naive = civil_to_unix(year, month, day, hour, minute).ok_or_else(wrong)?;
    let offset = match explicit_offset {
        Some(off) => off,
        None => {
            let off = zone.offset_for_local(naive)?;
            if !(MIN_OFFSET..=MAX_OFFSET).contains(&off) {
                return Err(
                    "Your time zone offset is outside -12:00 to +14:00. Write an explicit offset such as `+08:00`"
                        .into(),
                );
            }
            off
        }
    };
    let utc = naive as i64 - i64::from(offset) * 60;
    u64::try_from(utc).map_err(|_| wrong())
}

fn split_moment_offset(text: &str) -> Option<(&str, Option<i16>)> {
    if let Some(rest) = text.strip_suffix('Z').or_else(|| text.strip_suffix('z')) {
        return Some((rest.trim_end(), Some(0)));
    }
    if let Some((head, tail)) = text.rsplit_once(' ')
        && looks_like_offset(tail)
    {
        return Some((head.trim_end(), Some(parse_offset(tail)?)));
    }
    Some((text, None))
}
pub const ZONE_FALLBACK: &str = "Your time zone can't be read, so this is UTC";

/// A POSIX TZ rule (RFC 8536 section 3.3.1), used both for TZif v2+ footers and for `$TZ`.
#[derive(Clone, PartialEq, Eq, Debug)]
struct PosixRule {
    /// Standard UTC offset in minutes (e.g. -300 for EST5, +60 for CET-1).
    std_offset: i16,
    /// Optional DST offset and yearly transition rules.
    dst: Option<PosixDst>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
struct PosixDst {
    /// DST UTC offset in minutes (e.g. -240 for EDT, +120 for CEST).
    offset: i16,
    start: RuleDate,
    /// Seconds after 00:00 standard wall time (default 7200 = 02:00:00; RFC 8536 allows -167h..=167h).
    start_time: i32,
    end: RuleDate,
    /// Seconds after 00:00 DST wall time (default 7200 = 02:00:00).
    end_time: i32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum RuleDate {
    /// `Mm.n.d`: month 1..=12, week 1..=5 (5 = last), weekday 0..=6 (0 = Sun).
    MonthWeekDay { month: u8, week: u8, weekday: u8 },
    /// `Jn`: 1..=365, skipping Feb 29.
    JulianNoLeap(u16),
    /// `n`: 0..=365, counting Feb 29.
    JulianZero(u16),
}

impl PosixRule {
    /// Parses `std offset[dst[offset],start[/time],end[/time]]`.
    fn parse(spec: &str) -> Option<Self> {
        let s = spec.trim();
        if s.is_empty() || s.len() > 256 {
            return None;
        }
        let rest = take_tz_name(s)?;
        let (std_secs, rest) = take_posix_offset(rest, false)?;
        let std_offset = secs_in_day_min(-std_secs)?;
        if rest.is_empty() {
            return Some(PosixRule {
                std_offset,
                dst: None,
            });
        }
        let rest = take_tz_name(rest)?;
        let (dst_offset, rest) = if rest.starts_with(',') {
            let off = std_offset.checked_add(60)?;
            if !(-1_440..=1_440).contains(&off) {
                return None;
            }
            (off, rest)
        } else {
            let (dst_secs, rest) = take_posix_offset(rest, false)?;
            (secs_in_day_min(-dst_secs)?, rest)
        };
        let rest = rest.strip_prefix(',')?;
        let (start_part, end_part) = rest.split_once(',')?;
        if end_part.contains(',') {
            return None;
        }
        let (start, start_time) = parse_rule_date_time(start_part)?;
        let (end, end_time) = parse_rule_date_time(end_part)?;
        Some(PosixRule {
            std_offset,
            dst: Some(PosixDst {
                offset: dst_offset,
                start,
                start_time,
                end,
                end_time,
            }),
        })
    }

    /// UTC offset in minutes at `utc` seconds since 1970.
    fn offset_at(&self, utc: i64) -> i16 {
        let Some(dst) = &self.dst else {
            return self.std_offset;
        };
        let year = unix_year(utc);
        let mut trans = [(0i64, 0i16); 6];
        let mut n = 0;
        for y in [year - 1, year, year + 1] {
            if let Some(s) = transition_utc(y, dst.start, dst.start_time, self.std_offset) {
                trans[n] = (s, dst.offset);
                n += 1;
            }
            if let Some(e) = transition_utc(y, dst.end, dst.end_time, dst.offset) {
                trans[n] = (e, self.std_offset);
                n += 1;
            }
        }
        let slice = &mut trans[..n];
        slice.sort_by_key(|it| it.0);
        let idx = slice.partition_point(|it| it.0 <= utc);
        if idx == 0 {
            self.std_offset
        } else {
            slice[idx - 1].1
        }
    }
}

fn take_tz_name(s: &str) -> Option<&str> {
    if let Some(rest) = s.strip_prefix('<') {
        let end = rest.find('>')?;
        let name = &rest[..end];
        let ok = name.len() >= 3
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'-');
        ok.then_some(&rest[end + 1..])
    } else {
        let end = s
            .bytes()
            .position(|b| !b.is_ascii_alphabetic())
            .unwrap_or(s.len());
        (end >= 3).then_some(&s[end..])
    }
}

/// Parses `[+|-]hh[:mm[:ss]]` into signed seconds. `wide` allows RFC 8536 transition hours `-167..=167`.
fn take_posix_offset(s: &str, wide: bool) -> Option<(i32, &str)> {
    let (sign, rest) = match s.as_bytes().first()? {
        b'+' => (1i32, &s[1..]),
        b'-' => (-1i32, &s[1..]),
        _ => (1i32, s),
    };
    let (h, rest) = take_u32(rest, if wide { 3 } else { 2 })?;
    let max_h = if wide { 167 } else { 24 };
    if h > max_h {
        return None;
    }
    let (m, rest) = if let Some(after) = rest.strip_prefix(':') {
        let (m, r) = take_u32(after, 2)?;
        if m >= 60 {
            return None;
        }
        (m, r)
    } else {
        (0, rest)
    };
    let (sec, rest) = if let Some(after) = rest.strip_prefix(':') {
        let (sec, r) = take_u32(after, 2)?;
        if sec >= 60 {
            return None;
        }
        (sec, r)
    } else {
        (0, rest)
    };
    let total = (h as i32) * 3_600 + (m as i32) * 60 + (sec as i32);
    Some((sign * total, rest))
}

fn take_u32(s: &str, max_digits: usize) -> Option<(u32, &str)> {
    let len = s
        .bytes()
        .take(max_digits + 1)
        .take_while(|b| b.is_ascii_digit())
        .count();
    if len == 0 || len > max_digits {
        return None;
    }
    let val = s[..len].parse::<u32>().ok()?;
    Some((val, &s[len..]))
}

/// Keeps any offset within +/- 24 hours as it stands in a TZif file (historical LMT offsets like Manila's -15:56).
/// Range `-12:00..=+14:00` is enforced when `--at` or `--steps` actually uses an offset.
fn secs_in_day_min(secs: i32) -> Option<i16> {
    (-86_400..=86_400)
        .contains(&secs)
        .then_some((secs / 60) as i16)
}

fn parse_rule_date_time(part: &str) -> Option<(RuleDate, i32)> {
    let (date_str, time_secs) = match part.split_once('/') {
        Some((d, t)) => {
            let (secs, rest) = take_posix_offset(t, true)?;
            if !rest.is_empty() {
                return None;
            }
            (d, secs)
        }
        None => (part, 2 * 3_600),
    };
    let date = if let Some(m) = date_str.strip_prefix('M') {
        let mut parts = m.split('.');
        let month: u8 = parts.next()?.parse().ok()?;
        let week: u8 = parts.next()?.parse().ok()?;
        let weekday: u8 = parts.next()?.parse().ok()?;
        if parts.next().is_some()
            || !(1..=12).contains(&month)
            || !(1..=5).contains(&week)
            || weekday > 6
        {
            return None;
        }
        RuleDate::MonthWeekDay {
            month,
            week,
            weekday,
        }
    } else if let Some(j) = date_str.strip_prefix('J') {
        let n: u16 = j.parse().ok()?;
        if !(1..=365).contains(&n) {
            return None;
        }
        RuleDate::JulianNoLeap(n)
    } else {
        let n: u16 = date_str.parse().ok()?;
        if n > 365 {
            return None;
        }
        RuleDate::JulianZero(n)
    };
    Some((date, time_secs))
}

fn is_leap(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

/// Days since 1970-01-01 for `year-month-day` (works for any Gregorian year).
fn civil_days(year: i32, month: u8, day: u8) -> i64 {
    let y = i64::from(year) - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = (y - era * 400) as u64;
    let m = u64::from(month);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + u64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe as i64 - 719_468
}

/// Gregorian year of `utc` seconds since 1970.
fn unix_year(utc: i64) -> i32 {
    let z = utc.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (y + i64::from(m <= 2)) as i32
}

fn transition_utc(
    year: i32,
    date: RuleDate,
    time_secs: i32,
    offset_before_min: i16,
) -> Option<i64> {
    let days = match date {
        RuleDate::MonthWeekDay {
            month,
            week,
            weekday,
        } => {
            let first_day = civil_days(year, month, 1);
            // 1970-01-01 was Thursday (4 with Sun=0).
            let first_dow = (first_day + 4).rem_euclid(7) as u8;
            let first = 1 + (weekday + 7 - first_dow) % 7;
            let mut dom = first + (week - 1) * 7;
            let dim = days_in_month(year, month);
            if dom > dim {
                dom -= 7;
            }
            civil_days(year, month, dom)
        }
        RuleDate::JulianNoLeap(n) => {
            let doy = if is_leap(year) && n >= 60 {
                i64::from(n)
            } else {
                i64::from(n - 1)
            };
            civil_days(year, 1, 1) + doy
        }
        RuleDate::JulianZero(n) => civil_days(year, 1, 1) + i64::from(n),
    };
    Some(days * 86_400 + i64::from(time_secs) - i64::from(offset_before_min) * 60)
}

/// Time zone information loaded from TZif (`/etc/localtime` or `$TZ`) or a POSIX TZ rule.
#[derive(Clone, Debug)]
pub struct LocalZone {
    /// Sorted transitions: `(utc_seconds, offset_minutes_after)`.
    transitions: Vec<(i64, i16)>,
    /// Offset before the first transition (or the only fixed offset).
    initial: i16,
    /// Optional POSIX TZ rule for moments at or after the last transition (TZif v2+ footer or `$TZ`).
    footer: Option<PosixRule>,
}

impl LocalZone {
    pub fn utc() -> Self {
        LocalZone {
            transitions: vec![],
            initial: 0,
            footer: None,
        }
    }

    pub fn fixed(offset_min: i16) -> Self {
        LocalZone {
            transitions: vec![],
            initial: offset_min.clamp(MIN_OFFSET, MAX_OFFSET),
            footer: None,
        }
    }

    /// Reads the developer computer's local time zone from `TZ` or `/etc/localtime`.
    /// Returns `None` when it can't be read, so callers can warn instead of silently assuming UTC.
    pub fn try_system() -> Option<Self> {
        if let Ok(tz) = std::env::var("TZ") {
            return Self::from_tz(&tz);
        }
        let bytes = fs::read("/etc/localtime").ok()?;
        Self::parse_tzif(&bytes)
    }

    /// Reads the system time zone, or returns UTC together with [`ZONE_FALLBACK`].
    pub fn system_or_utc() -> (Self, Option<&'static str>) {
        match Self::try_system() {
            Some(zone) => (zone, None),
            None => (Self::utc(), Some(ZONE_FALLBACK)),
        }
    }

    /// Parses a `TZ` env var value: `UTC`, fixed offset (`+05:30`), POSIX rule (`EST5EDT,M3.2.0,M11.1.0`,
    /// `IST-5:30`, `UTC+5`), `:path`, or zoneinfo name (`America/New_York`).
    pub fn from_tz(spec: &str) -> Option<Self> {
        let spec = spec.trim();
        if spec.is_empty() || spec.eq_ignore_ascii_case("utc") || spec.eq_ignore_ascii_case("gmt") {
            return Some(Self::utc());
        }
        if let Some(off) = parse_offset(spec) {
            return Some(Self::fixed(off));
        }
        if let Some(path) = spec.strip_prefix(':') {
            return fs::read(path).ok().and_then(|b| Self::parse_tzif(&b));
        }
        if let Some(rule) = PosixRule::parse(spec) {
            return Some(LocalZone {
                transitions: vec![],
                initial: rule.std_offset,
                footer: Some(rule),
            });
        }
        // Zoneinfo name such as `Asia/Kolkata` or `America/New_York`.
        if !spec.contains("..") && !spec.starts_with('/') && !spec.contains('\0') {
            for root in ["/usr/share/zoneinfo", "/var/db/timezone/zoneinfo"] {
                let path = Path::new(root).join(spec);
                if let Ok(bytes) = fs::read(path)
                    && let Some(zone) = Self::parse_tzif(&bytes)
                {
                    return Some(zone);
                }
            }
        }
        None
    }

    /// UTC offset in minutes at `utc` seconds since 1970.
    pub fn offset_at(&self, utc: u64) -> i16 {
        self.offset_at_i64(utc as i64)
    }

    fn offset_at_i64(&self, t: i64) -> i16 {
        if let Some((last_t, last_off)) = self.transitions.last().copied() {
            if t >= last_t {
                return self
                    .footer
                    .as_ref()
                    .map_or(last_off, |rule| rule.offset_at(t));
            }
            let idx = self.transitions.partition_point(|it| it.0 <= t);
            if idx == 0 {
                self.initial
            } else {
                self.transitions[idx - 1].1
            }
        } else {
            self.footer
                .as_ref()
                .map_or(self.initial, |rule| rule.offset_at(t))
        }
    }

    /// Resolves the offset for a local wall-clock timestamp (`naive` = civil_to_unix of local Y-M-D H:M).
    /// Refuses nonexistent times in a spring-forward gap; picks the earlier occurrence on fall-back overlap.
    pub fn offset_for_local(&self, naive: u64) -> Result<i16, String> {
        let naive_i = naive as i64;
        if self.transitions.is_empty() && self.footer.is_none() {
            return Ok(self.initial);
        }
        let mut candidates: Vec<i16> = Vec::new();
        let mut add = |off: i16| {
            if !candidates.contains(&off) {
                candidates.push(off);
            }
        };
        add(self.offset_at_i64(naive_i - 86_400));
        add(self.offset_at_i64(naive_i));
        add(self.offset_at_i64(naive_i + 86_400));
        if let Some(rule) = &self.footer {
            add(rule.std_offset);
            if let Some(dst) = &rule.dst {
                add(dst.offset);
            }
        }
        let approx_idx = self.transitions.partition_point(|it| it.0 <= naive_i);
        let lo = approx_idx.saturating_sub(2);
        let hi = (approx_idx + 2).min(self.transitions.len());
        if lo == 0 {
            add(self.initial);
        }
        for &(_, off) in &self.transitions[lo..hi] {
            add(off);
        }
        // Larger offset gives an earlier UTC moment (pre-fallback DST occurrence).
        candidates.sort_by(|a, b| b.cmp(a));
        for off in candidates {
            let utc = naive_i - i64::from(off) * 60;
            if utc >= 0 && self.offset_at_i64(utc) == off {
                return Ok(off);
            }
        }
        Err("That time doesn't exist in your time zone because clocks jump forward. Write it with `UTC` or an offset such as `+02:00`".into())
    }

    /// Shows a UTC moment in local time and in UTC (or only UTC when local offset is 0).
    pub fn show_both(&self, utc: u64) -> String {
        let off = self.offset_at(utc);
        if off == 0 {
            when(utc)
        } else {
            format!("{} ({})", format_offset(utc, off), when(utc))
        }
    }

    /// Parses RFC 8536 TZif bytes (v1, v2, v3, v4 and later), including the POSIX TZ footer, without `unsafe`.
    pub fn parse_tzif(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < 44 || bytes.len() > 2 << 20 || &bytes[0..4] != b"TZif" {
            return None;
        }
        let version = bytes[4];
        if version != 0 && !(b'2'..=b'9').contains(&version) {
            return None;
        }
        let u32_at = |buf: &[u8], off: usize| -> Option<usize> {
            let chunk: [u8; 4] = buf.get(off..off + 4)?.try_into().ok()?;
            Some(u32::from_be_bytes(chunk) as usize)
        };
        let block_end = |buf: &[u8], wide: bool| -> Option<(usize, usize, usize)> {
            let isut = u32_at(buf, 20)?;
            let isstd = u32_at(buf, 24)?;
            let leap = u32_at(buf, 28)?;
            let time = u32_at(buf, 32)?;
            let ty = u32_at(buf, 36)?;
            let ch = u32_at(buf, 40)?;
            if ty == 0
                || time > 100_000
                || ty > 10_000
                || ch > 100_000
                || leap > 10_000
                || isstd > 10_000
                || isut > 10_000
            {
                return None;
            }
            let t_size = if wide { 8 } else { 4 };
            let leap_size = if wide { 12 } else { 8 };
            let end = 44usize
                .checked_add(time.checked_mul(t_size)?)?
                .checked_add(time)?
                .checked_add(ty.checked_mul(6)?)?
                .checked_add(ch)?
                .checked_add(leap.checked_mul(leap_size)?)?
                .checked_add(isstd)?
                .checked_add(isut)?;
            (end <= buf.len()).then_some((time, ty, end))
        };
        let (buf, wide) = if version >= b'2' {
            let (_, _, start) = block_end(bytes, false)?;
            let second = bytes.get(start..)?;
            if second.len() < 44 || &second[0..4] != b"TZif" {
                return None;
            }
            (second, true)
        } else {
            (bytes, false)
        };
        let (time_cnt, type_cnt, data_end) = block_end(buf, wide)?;
        let t_size = if wide { 8 } else { 4 };
        let times_end = 44 + time_cnt * t_size;
        let idx_end = times_end + time_cnt;
        let mut offsets = Vec::with_capacity(type_cnt);
        for i in 0..type_cnt {
            let base = idx_end + i * 6;
            let secs = i32::from_be_bytes(buf.get(base..base + 4)?.try_into().ok()?);
            let mins = secs_in_day_min(secs)?;
            offsets.push(mins);
        }
        let mut transitions = Vec::with_capacity(time_cnt);
        for i in 0..time_cnt {
            let t = if wide {
                let base = 44 + i * 8;
                i64::from_be_bytes(buf.get(base..base + 8)?.try_into().ok()?)
            } else {
                let base = 44 + i * 4;
                i64::from(i32::from_be_bytes(
                    buf.get(base..base + 4)?.try_into().ok()?,
                ))
            };
            let ty = usize::from(*buf.get(times_end + i)?);
            let off = *offsets.get(ty)?;
            transitions.push((t, off));
        }
        let footer = if wide {
            let raw = buf.get(data_end..)?;
            let text = std::str::from_utf8(raw).ok()?;
            let inner = text.strip_prefix('\n')?.strip_suffix('\n')?;
            if inner.is_empty() {
                None
            } else {
                Some(PosixRule::parse(inner)?)
            }
        } else {
            None
        };
        Some(LocalZone {
            transitions,
            initial: offsets[0],
            footer,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use drip_server_core::Hours;

    /// Builds a minimal RFC 8536 slim TZif file (v2, v3, or v4+) with the given 64-bit transitions and footer.
    fn make_slim_tzif(
        version: u8,
        initial_secs: i32,
        transitions: &[(i64, i32)],
        footer: &str,
    ) -> Vec<u8> {
        let mut out = Vec::new();
        // Empty v1 header (44 bytes, 1 dummy ttinfo, 1 abbr char '\0').
        out.extend_from_slice(b"TZif");
        out.push(version);
        out.extend_from_slice(&[0u8; 15]);
        out.extend_from_slice(&0u32.to_be_bytes()); // isut
        out.extend_from_slice(&0u32.to_be_bytes()); // isstd
        out.extend_from_slice(&0u32.to_be_bytes()); // leap
        out.extend_from_slice(&0u32.to_be_bytes()); // time
        out.extend_from_slice(&1u32.to_be_bytes()); // type
        out.extend_from_slice(&1u32.to_be_bytes()); // char
        out.extend_from_slice(&initial_secs.to_be_bytes());
        out.extend_from_slice(&[0u8, 0u8]); // isdst, abbrind
        out.push(0u8); // '\0'

        // 64-bit v2+ block.
        let mut offsets = vec![initial_secs];
        for &(_, off) in transitions {
            if !offsets.contains(&off) {
                offsets.push(off);
            }
        }
        out.extend_from_slice(b"TZif");
        out.push(version);
        out.extend_from_slice(&[0u8; 15]);
        out.extend_from_slice(&0u32.to_be_bytes()); // isut
        out.extend_from_slice(&0u32.to_be_bytes()); // isstd
        out.extend_from_slice(&0u32.to_be_bytes()); // leap
        out.extend_from_slice(&(transitions.len() as u32).to_be_bytes());
        out.extend_from_slice(&(offsets.len() as u32).to_be_bytes());
        out.extend_from_slice(&1u32.to_be_bytes()); // char
        for &(t, _) in transitions {
            out.extend_from_slice(&t.to_be_bytes());
        }
        for &(_, off) in transitions {
            let idx = offsets.iter().position(|it| *it == off).unwrap() as u8;
            out.push(idx);
        }
        for &off in &offsets {
            out.extend_from_slice(&off.to_be_bytes());
            out.extend_from_slice(&[0u8, 0u8]);
        }
        out.push(0u8); // '\0'
        // Footer: `\n<rule>\n`
        out.push(b'\n');
        out.extend_from_slice(footer.as_bytes());
        out.push(b'\n');
        out
    }

    #[test]
    fn moments_and_local_zone_handle_offsets_and_dst() {
        let ist = LocalZone::fixed(330);
        let t = parse_moment("2026-12-28 09:00", &ist).unwrap();
        assert_eq!(when(t), "2026-12-28 03:30 UTC");
        assert_eq!(
            ist.show_both(t),
            "2026-12-28 09:00 +05:30 (2026-12-28 03:30 UTC)"
        );
        let explicit = parse_moment("2026-12-28 09:00 UTC", &ist).unwrap();
        assert_eq!(when(explicit), "2026-12-28 09:00 UTC");
        let explicit_off = parse_moment("2026-12-28 09:00 -05:00", &ist).unwrap();
        assert_eq!(when(explicit_off), "2026-12-28 14:00 UTC");
        assert_eq!(LocalZone::from_tz("IST-5:30").unwrap().offset_at(t), 330);
        assert_eq!(LocalZone::from_tz("UTC+5").unwrap().offset_at(t), -300);
        assert_eq!(
            LocalZone::from_tz("<+0530>-5:30").unwrap().offset_at(t),
            330
        );
        assert!(LocalZone::from_tz("Not/ARealZone").is_none());

        for bad in ["2026-02-29 09:00", "2026-12-28", "2026-12-28 24:00", "soon"] {
            assert!(parse_moment(bad, &ist).is_err(), "{bad}");
        }
    }

    #[test]
    fn slim_tzif_new_york_and_berlin_summer_winter_and_changes() {
        // Slim New York: last explicit transition in 2007, footer carries 2007+ rules.
        let ny_2007 = civil_to_unix(2007, 11, 4, 6, 0).unwrap() as i64;
        let ny_bytes = make_slim_tzif(
            b'2',
            -5 * 3600,
            &[(ny_2007, -5 * 3600)],
            "EST5EDT,M3.2.0,M11.1.0",
        );
        let ny = LocalZone::parse_tzif(&ny_bytes).unwrap();
        let ny_env = LocalZone::from_tz("EST5EDT,M3.2.0,M11.1.0").unwrap();
        for zone in [&ny, &ny_env] {
            // Winter 2027 (EST = -05:00)
            assert_eq!(
                when(parse_moment("2027-01-15 09:00", zone).unwrap()),
                "2027-01-15 14:00 UTC"
            );
            // Summer 2027 (EDT = -04:00)
            assert_eq!(
                when(parse_moment("2027-07-01 09:00", zone).unwrap()),
                "2027-07-01 13:00 UTC"
            );
            // Spring forward 2027-03-14: 02:00 EST -> 03:00 EDT (2nd Sunday of March).
            assert_eq!(
                when(parse_moment("2027-03-14 01:30", zone).unwrap()),
                "2027-03-14 06:30 UTC"
            );
            assert!(parse_moment("2027-03-14 02:30", zone).is_err());
            assert_eq!(
                when(parse_moment("2027-03-14 03:30", zone).unwrap()),
                "2027-03-14 07:30 UTC"
            );
            // Fall back 2027-11-07: 02:00 EDT -> 01:00 EST (1st Sunday of November).
            // 01:30 occurs twice; picks the earlier EDT (-04:00 -> 05:30 UTC) occurrence.
            assert_eq!(
                when(parse_moment("2027-11-07 01:30", zone).unwrap()),
                "2027-11-07 05:30 UTC"
            );
            assert_eq!(
                when(parse_moment("2027-11-07 02:30", zone).unwrap()),
                "2027-11-07 07:30 UTC"
            );
        }

        // Slim Berlin (v4 header to verify version >= 4 works too): CET-1CEST,M3.5.0,M10.5.0/3
        let berlin_2007 = civil_to_unix(2007, 10, 28, 1, 0).unwrap() as i64;
        let berlin_bytes = make_slim_tzif(
            b'4',
            3600,
            &[(berlin_2007, 3600)],
            "CET-1CEST,M3.5.0,M10.5.0/3",
        );
        let berlin = LocalZone::parse_tzif(&berlin_bytes).unwrap();
        // Winter 2027 (CET = +01:00)
        assert_eq!(
            when(parse_moment("2027-01-15 09:00", &berlin).unwrap()),
            "2027-01-15 08:00 UTC"
        );
        // Summer 2027 (CEST = +02:00)
        assert_eq!(
            when(parse_moment("2027-07-01 09:00", &berlin).unwrap()),
            "2027-07-01 07:00 UTC"
        );
        // Spring forward 2027-03-28: 02:00 CET -> 03:00 CEST (last Sunday of March).
        assert_eq!(
            when(parse_moment("2027-03-28 01:30", &berlin).unwrap()),
            "2027-03-28 00:30 UTC"
        );
        assert!(parse_moment("2027-03-28 02:30", &berlin).is_err());
        assert_eq!(
            when(parse_moment("2027-03-28 03:30", &berlin).unwrap()),
            "2027-03-28 01:30 UTC"
        );
        // Fall back 2027-10-31: 03:00 CEST -> 02:00 CET (last Sunday of October).
        assert_eq!(
            when(parse_moment("2027-10-31 02:30", &berlin).unwrap()),
            "2027-10-31 00:30 UTC"
        );
        assert_eq!(
            when(parse_moment("2027-10-31 03:30", &berlin).unwrap()),
            "2027-10-31 02:30 UTC"
        );

        // J form (skips Feb 29): J60 is Mar 1 in both non-leap 2027 and leap 2028.
        let j_zone = LocalZone::from_tz("STD0DST-1,J60/2,J300/2").unwrap();
        assert_eq!(
            when(parse_moment("2027-03-01 01:30", &j_zone).unwrap()),
            "2027-03-01 01:30 UTC"
        );
        assert_eq!(
            when(parse_moment("2027-03-01 03:30", &j_zone).unwrap()),
            "2027-03-01 02:30 UTC"
        );
        assert_eq!(
            when(parse_moment("2028-02-29 12:00", &j_zone).unwrap()),
            "2028-02-29 12:00 UTC"
        );
        assert_eq!(
            when(parse_moment("2028-03-01 03:30", &j_zone).unwrap()),
            "2028-03-01 02:30 UTC"
        );

        // Zero-based n form (counts Feb 29): day 59 is Mar 1 in 2027, Feb 29 in leap 2028!
        let n_zone = LocalZone::from_tz("STD0DST-1,59/2,300/2").unwrap();
        assert_eq!(
            when(parse_moment("2027-03-01 03:30", &n_zone).unwrap()),
            "2027-03-01 02:30 UTC"
        );
        assert_eq!(
            when(parse_moment("2028-02-29 03:30", &n_zone).unwrap()),
            "2028-02-29 02:30 UTC"
        );

        // Southern hemisphere (DST spans Dec/Jan): Sydney AEST-10AEDT,M10.1.0,M4.1.0/3
        let syd = LocalZone::from_tz("AEST-10AEDT,M10.1.0,M4.1.0/3").unwrap();
        assert_eq!(
            when(parse_moment("2027-01-15 09:00", &syd).unwrap()),
            "2027-01-14 22:00 UTC"
        );
        assert_eq!(
            when(parse_moment("2027-07-01 09:00", &syd).unwrap()),
            "2027-06-30 23:00 UTC"
        );

        // Real historical LMT shape: Asia/Manila starts at -15:56 (-57360s) and ends at +08:00 (+28800s), footer PST-8.
        let manila_1978 = civil_to_unix(1978, 9, 21, 15, 0).unwrap() as i64;
        let manila_bytes = make_slim_tzif(
            b'2',
            -(15 * 3600 + 56 * 60),
            &[(manila_1978, 8 * 3600)],
            "PST-8",
        );
        let manila = LocalZone::parse_tzif(&manila_bytes).unwrap();
        assert_eq!(
            when(parse_moment("2027-07-01 09:00", &manila).unwrap()),
            "2027-07-01 01:00 UTC"
        );
        // Real historical Alaska shape: starts at +14:52 (+53520s), ends at -09:00, footer AKST9AKDT,M3.2.0,M11.1.0.
        let ak_2007 = civil_to_unix(2007, 11, 4, 10, 0).unwrap() as i64;
        let ak_bytes = make_slim_tzif(
            b'2',
            14 * 3600 + 52 * 60,
            &[(ak_2007, -9 * 3600)],
            "AKST9AKDT,M3.2.0,M11.1.0",
        );
        let ak = LocalZone::parse_tzif(&ak_bytes).unwrap();
        assert_eq!(
            when(parse_moment("2027-01-15 09:00", &ak).unwrap()),
            "2027-01-15 18:00 UTC"
        );
        assert_eq!(
            when(parse_moment("2027-07-01 09:00", &ak).unwrap()),
            "2027-07-01 17:00 UTC"
        );
        // An out-of-range offset that IS used at the requested moment is refused by `--at` and `--steps`.
        let wide_only =
            LocalZone::parse_tzif(&make_slim_tzif(b'2', -15 * 3600, &[], "OLD15")).unwrap();
        assert!(parse_moment("2027-07-01 09:00", &wide_only).is_err());
        assert!(Hours::read("mon-fri 9-17", -15 * 60).is_err());
    }

    #[test]
    fn real_zoneinfo_files_parse_and_match_date() {
        let root = Path::new("/usr/share/zoneinfo");
        if !root.is_dir() {
            return;
        }
        let mut stack = vec![root.to_path_buf()];
        let mut parsed = 0usize;
        while let Some(dir) = stack.pop() {
            let Ok(entries) = fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                let Ok(meta) = fs::symlink_metadata(&path) else {
                    continue;
                };
                if meta.is_dir() {
                    stack.push(path);
                } else if meta.is_file() || meta.file_type().is_symlink() {
                    let Ok(bytes) = fs::read(&path) else {
                        continue;
                    };
                    if bytes.starts_with(b"TZif") {
                        assert!(
                            LocalZone::parse_tzif(&bytes).is_some(),
                            "failed to parse {}",
                            path.display()
                        );
                        parsed += 1;
                    }
                }
            }
        }
        assert!(parsed > 100, "expected real tzdata files, got {parsed}");

        // Compare real moments against `date` (GNU `-d @ts` or BSD `-r ts`).
        let date_offset = |tz: &str, ts: u64| -> Option<i16> {
            let out = std::process::Command::new("date")
                .env("TZ", tz)
                .args(["-d", &format!("@{ts}"), "+%z"])
                .output()
                .ok()
                .filter(|o| o.status.success())
                .or_else(|| {
                    std::process::Command::new("date")
                        .env("TZ", tz)
                        .args(["-r", &ts.to_string(), "+%z"])
                        .output()
                        .ok()
                        .filter(|o| o.status.success())
                })?;
            let raw = String::from_utf8(out.stdout).ok()?;
            let s = raw.trim();
            if s.len() != 5 {
                return None;
            }
            let sign: i16 = if s.starts_with('-') { -1 } else { 1 };
            let h: i16 = s[1..3].parse().ok()?;
            let m: i16 = s[3..5].parse().ok()?;
            Some(sign * (h * 60 + m))
        };
        let moments = [
            civil_to_unix(2027, 1, 15, 12, 0).unwrap(),
            civil_to_unix(2027, 3, 20, 12, 0).unwrap(),
            civil_to_unix(2027, 7, 1, 12, 0).unwrap(),
            civil_to_unix(2027, 11, 2, 12, 0).unwrap(),
        ];
        for tz in [
            "America/New_York",
            "Europe/Berlin",
            "Asia/Manila",
            "America/Anchorage",
            "America/Juneau",
            "America/Sitka",
            "America/Nome",
            "Asia/Kolkata",
            "Australia/Sydney",
            "Europe/Dublin",
            "Pacific/Kiritimati",
            "Pacific/Chatham",
        ] {
            if !root.join(tz).exists() {
                continue;
            }
            let zone = LocalZone::from_tz(tz).unwrap_or_else(|| panic!("from_tz({tz})"));
            for ts in moments {
                if let Some(want) = date_offset(tz, ts) {
                    assert_eq!(zone.offset_at(ts), want, "{tz} at {ts}");
                }
            }
        }
    }

    #[test]
    fn tzif_and_posix_never_panic_on_cut_or_random_bytes() {
        let ny_2007 = civil_to_unix(2007, 11, 4, 6, 0).unwrap() as i64;
        let good = make_slim_tzif(
            b'3',
            -5 * 3600,
            &[(ny_2007, -5 * 3600)],
            "EST5EDT,M3.2.0,M11.1.0",
        );
        assert!(LocalZone::parse_tzif(&good).is_some());
        // Every cut prefix must return None cleanly, never panic.
        for cut in 0..good.len() {
            assert!(LocalZone::parse_tzif(&good[..cut]).is_none(), "cut {cut}");
        }
        // Corrupted footer must return None.
        let bad_footer = make_slim_tzif(b'3', 0, &[], "EST5EDT,M13.9.9");
        assert!(LocalZone::parse_tzif(&bad_footer).is_none());

        // 2,000 pseudo-random byte slices and mutated TZif payloads.
        let mut seed = 0x5EED_CAFE_1234_5678u64;
        let mut next_u64 = || {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            seed
        };
        for i in 0..2000 {
            let len = (next_u64() as usize) % 256;
            let mut buf = vec![0u8; len];
            for b in &mut buf {
                *b = (next_u64() >> 56) as u8;
            }
            if i % 3 == 0 && buf.len() >= 44 {
                buf[0..4].copy_from_slice(b"TZif");
                buf[4] = if i % 2 == 0 { b'3' } else { 0 };
            }
            let _ = LocalZone::parse_tzif(&buf);
            if let Ok(s) = std::str::from_utf8(&buf) {
                let _ = PosixRule::parse(s);
            }
        }
    }
}
