//! Moments (`--at`), working hours for steps (`--steps`), and the local time zone of a developer's computer.
//! Pure standard Rust (no external crates, no `unsafe`): reads RFC 8536 TZif files (`/etc/localtime` or `$TZ`)
//! on Unix, and stores fixed UTC offsets in the server log so replay is deterministic everywhere.

use std::fmt;
use std::fs;
use std::path::Path;

use drip_release::when;

const DAY_NAMES: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];
const MIN_OFFSET: i16 = -12 * 60;
const MAX_OFFSET: i16 = 14 * 60;

/// When automatic steps of a plan may run: e.g. `mon-fri 9-17 +05:30` or `mon-fri 9-17 UTC`.
/// Fixed UTC offset so the log replays identically on every server, container and developer computer.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Hours {
    /// Bit 0 = mon .. bit 6 = sun. Never 0.
    pub days: u8,
    /// Inclusive start hour, 0..24.
    pub start: u8,
    /// Exclusive end hour, 1..=24, strictly greater than `start`.
    pub end: u8,
    /// Fixed UTC offset in minutes (-720..=840).
    pub offset: i16,
}

impl Hours {
    /// Parses user input (`mon-fri 9-17`, `9-17 +05:30`, `mon,wed,fri 8-18 UTC`, or `any`/empty -> `None`).
    /// When no offset is written, uses `default_offset` (in minutes).
    pub fn read(text: &str, default_offset: i16) -> Result<Option<Self>, String> {
        let trimmed = text.trim();
        if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("any") {
            return Ok(None);
        }
        let wrong = || {
            format!(
                "`{text}` isn't a step window. Write it as `mon-fri 9-17`, `mon-fri 9-17 +05:30`, `9-17 UTC` or `any`"
            )
        };
        let mut parts: Vec<&str> = trimmed.split_whitespace().collect();
        if parts.is_empty() || parts.len() > 3 {
            return Err(wrong());
        }
        let offset = if parts.len() >= 2 && looks_like_offset(parts[parts.len() - 1]) {
            let tok = parts.pop().unwrap();
            parse_offset(tok).ok_or_else(wrong)?
        } else {
            default_offset.clamp(MIN_OFFSET, MAX_OFFSET)
        };
        let (days, hours) = match parts.as_slice() {
            [hours] => (0x7f, *hours),
            [days, hours] => (parse_days(days).ok_or_else(wrong)?, *hours),
            _ => return Err(wrong()),
        };
        let (start, end) = parse_hour_range(hours).ok_or_else(wrong)?;
        Ok(Some(Hours {
            days,
            start,
            end,
            offset,
        }))
    }

    /// Strict canonical decoder for the server log. Always requires an explicit offset and canonical form.
    pub fn decode(text: &str) -> Option<Self> {
        let parts: Vec<&str> = text.split(' ').collect();
        let [days, hours, offset] = parts.as_slice() else {
            return None;
        };
        let out = Hours {
            days: parse_days(days)?,
            start: parse_hour_range(hours)?.0,
            end: parse_hour_range(hours)?.1,
            offset: parse_offset(offset)?,
        };
        (out.to_string() == text).then_some(out)
    }

    /// Whether `utc` (seconds since 1970) falls inside these days and hours.
    pub fn allows(&self, utc: u64) -> bool {
        let local = utc as i64 + i64::from(self.offset) * 60;
        let day_num = local.div_euclid(86_400);
        // 1970-01-01 was Thursday (index 3 when Mon=0).
        let weekday = (day_num + 3).rem_euclid(7) as u8;
        let sec = local.rem_euclid(86_400);
        let hour = (sec / 3_600) as u8;
        (self.days & (1 << weekday)) != 0 && hour >= self.start && hour < self.end
    }

    /// The earliest UTC moment `>= utc` where `allows` is true.
    pub fn next_at_or_after(&self, utc: u64) -> u64 {
        if self.allows(utc) {
            return utc;
        }
        let off = i64::from(self.offset) * 60;
        let local = utc as i64 + off;
        let day_num = local.div_euclid(86_400);
        let sec = local.rem_euclid(86_400);
        let weekday = (day_num + 3).rem_euclid(7) as u8;
        let start_sec = i64::from(self.start) * 3_600;
        if (self.days & (1 << weekday)) != 0 && sec < start_sec {
            return (day_num * 86_400 + start_sec - off).max(0) as u64;
        }
        for add in 1..=7i64 {
            let next_wd = (day_num + add + 3).rem_euclid(7) as u8;
            if (self.days & (1 << next_wd)) != 0 {
                return ((day_num + add) * 86_400 + start_sec - off).max(0) as u64;
            }
        }
        utc
    }
}

impl fmt::Display for Hours {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(
            f,
            "{} {}-{} {}",
            format_days(self.days),
            self.start,
            self.end,
            format_utc_offset(self.offset)
        )
    }
}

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

fn parse_day(name: &str) -> Option<u8> {
    let lower = name.to_ascii_lowercase();
    DAY_NAMES
        .iter()
        .position(|it| *it == lower)
        .map(|it| it as u8)
}

fn parse_days(text: &str) -> Option<u8> {
    if text.eq_ignore_ascii_case("all") {
        return Some(0x7f);
    }
    let mut mask = 0u8;
    for part in text.split(',') {
        if part.is_empty() {
            return None;
        }
        if let Some((a, b)) = part.split_once('-') {
            let a = parse_day(a)?;
            let b = parse_day(b)?;
            let mut d = a;
            loop {
                mask |= 1 << d;
                if d == b {
                    break;
                }
                d = (d + 1) % 7;
            }
        } else {
            mask |= 1 << parse_day(part)?;
        }
    }
    (mask != 0).then_some(mask)
}

fn format_days(mask: u8) -> String {
    if mask == 0x7f {
        return "all".into();
    }
    let mut parts = Vec::new();
    let mut i = 0u8;
    while i < 7 {
        if (mask & (1 << i)) == 0 {
            i += 1;
            continue;
        }
        let start = i;
        while i + 1 < 7 && (mask & (1 << (i + 1))) != 0 {
            i += 1;
        }
        if i > start {
            parts.push(format!(
                "{}-{}",
                DAY_NAMES[start as usize], DAY_NAMES[i as usize]
            ));
        } else {
            parts.push(DAY_NAMES[start as usize].to_string());
        }
        i += 1;
    }
    parts.join(",")
}

fn parse_hour_range(text: &str) -> Option<(u8, u8)> {
    let (a, b) = text.split_once('-')?;
    let num = |s: &str| -> Option<u8> {
        let ok = (1..=2).contains(&s.len()) && s.bytes().all(|c| c.is_ascii_digit());
        ok.then(|| s.parse().ok()).flatten()
    };
    let (start, end) = (num(a)?, num(b)?);
    (start < end && end <= 24).then_some((start, end))
}

/// Converts a civil date/time (year >= 1970) to Unix seconds (treating it as UTC).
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

/// Formats `utc` in a fixed offset: `2026-12-28 09:00 +05:30` or `2026-12-28 03:30 UTC`.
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
        None => zone.offset_for_local(naive)?,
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

/// Time zone information loaded from TZif (`/etc/localtime` or `$TZ`) or a fixed offset.
#[derive(Clone, Debug)]
pub struct LocalZone {
    /// Sorted transitions: `(utc_seconds, offset_minutes_after)`.
    transitions: Vec<(i64, i16)>,
    /// Offset before the first transition (or the only fixed offset).
    initial: i16,
}

impl LocalZone {
    pub fn utc() -> Self {
        LocalZone {
            transitions: vec![],
            initial: 0,
        }
    }

    pub fn fixed(offset_min: i16) -> Self {
        LocalZone {
            transitions: vec![],
            initial: offset_min.clamp(MIN_OFFSET, MAX_OFFSET),
        }
    }

    /// Reads the developer computer's local time zone from `TZ` or `/etc/localtime`, falling back to UTC.
    pub fn system() -> Self {
        if let Ok(tz) = std::env::var("TZ") {
            return Self::from_tz(&tz).unwrap_or_else(Self::utc);
        }
        fs::read("/etc/localtime")
            .ok()
            .and_then(|bytes| Self::parse_tzif(&bytes))
            .unwrap_or_else(Self::utc)
    }

    /// Parses a `TZ` env var value: `UTC`, fixed offset (`+05:30`, `IST-5:30`, `UTC+5`), `:path`, or zoneinfo name.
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
        if let Some(off) = parse_posix_fixed(spec) {
            return Some(Self::fixed(off));
        }
        // Zoneinfo name such as `Asia/Kolkata` or `America/New_York`.
        if !spec.contains("..") && !spec.starts_with('/') {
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
        let t = utc as i64;
        let idx = self.transitions.partition_point(|it| it.0 <= t);
        if idx == 0 {
            self.initial
        } else {
            self.transitions[idx - 1].1
        }
    }

    /// Resolves the offset for a local wall-clock timestamp (`naive` = civil_to_unix of local Y-M-D H:M).
    /// Refuses nonexistent times in a spring-forward gap; picks the earlier occurrence on fall-back overlap.
    pub fn offset_for_local(&self, naive: u64) -> Result<i16, String> {
        let naive_i = naive as i64;
        if self.transitions.is_empty() {
            return Ok(self.initial);
        }
        // Collect candidate offsets near `naive` (within +/- 2 days).
        let mut candidates: Vec<i16> = Vec::new();
        let mut add = |off: i16| {
            if !candidates.contains(&off) {
                candidates.push(off);
            }
        };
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
            if utc >= 0 && self.offset_at(utc as u64) == off {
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

    /// Parses RFC 8536 TZif v1/v2/v3 bytes without `unsafe`.
    pub fn parse_tzif(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < 44 || &bytes[0..4] != b"TZif" {
            return None;
        }
        let version = bytes[4];
        let u32_at = |buf: &[u8], off: usize| -> Option<usize> {
            let chunk: [u8; 4] = buf.get(off..off + 4)?.try_into().ok()?;
            Some(u32::from_be_bytes(chunk) as usize)
        };
        let skip_v1 = |buf: &[u8]| -> Option<usize> {
            let isut = u32_at(buf, 20)?;
            let isstd = u32_at(buf, 24)?;
            let leap = u32_at(buf, 28)?;
            let time = u32_at(buf, 32)?;
            let ty = u32_at(buf, 36)?;
            let ch = u32_at(buf, 40)?;
            Some(44 + time * 4 + time + ty * 6 + ch + leap * 8 + isstd + isut)
        };
        let (buf, wide) = if version == b'2' || version == b'3' {
            let start = skip_v1(bytes)?;
            let second = bytes.get(start..)?;
            if second.len() < 44 || &second[0..4] != b"TZif" {
                return None;
            }
            (second, true)
        } else {
            (bytes, false)
        };
        let time_cnt = u32_at(buf, 32)?;
        let type_cnt = u32_at(buf, 36)?;
        if type_cnt == 0 || time_cnt > 100_000 || type_cnt > 10_000 {
            return None;
        }
        let t_size = if wide { 8 } else { 4 };
        let times_end = 44 + time_cnt * t_size;
        let idx_end = times_end + time_cnt;
        let types_end = idx_end + type_cnt * 6;
        if buf.len() < types_end {
            return None;
        }
        let mut offsets = Vec::with_capacity(type_cnt);
        for i in 0..type_cnt {
            let base = idx_end + i * 6;
            let secs = i32::from_be_bytes(buf[base..base + 4].try_into().ok()?);
            let mins = (secs / 60).clamp(i32::from(MIN_OFFSET), i32::from(MAX_OFFSET)) as i16;
            offsets.push(mins);
        }
        let mut transitions = Vec::with_capacity(time_cnt);
        for i in 0..time_cnt {
            let t = if wide {
                let base = 44 + i * 8;
                i64::from_be_bytes(buf[base..base + 8].try_into().ok()?)
            } else {
                let base = 44 + i * 4;
                i64::from(i32::from_be_bytes(buf[base..base + 4].try_into().ok()?))
            };
            let ty = usize::from(buf[times_end + i]);
            let off = *offsets.get(ty)?;
            transitions.push((t, off));
        }
        Some(LocalZone {
            transitions,
            initial: offsets[0],
        })
    }
}

/// Parses a fixed POSIX TZ string such as `UTC+5` (UTC-5), `IST-5:30` (UTC+5:30) — POSIX sign is inverted!
fn parse_posix_fixed(spec: &str) -> Option<i16> {
    let idx = spec.find(|c: char| c.is_ascii_digit() || c == '+' || c == '-')?;
    let name = &spec[..idx];
    if name.len() < 3 || !name.bytes().all(|b| b.is_ascii_alphabetic()) {
        return None;
    }
    let rest = &spec[idx..];
    // Reject DST rules (e.g. `EST5EDT,...`); those need a TZif file.
    if rest.contains(|c: char| c.is_ascii_alphabetic() || c == ',') {
        return None;
    }
    let (posix_sign, digits) = match rest.as_bytes().first()? {
        b'+' => (1i16, &rest[1..]),
        b'-' => (-1i16, &rest[1..]),
        _ => (1i16, rest),
    };
    let (h_str, m_str) = match digits.split_once(':') {
        Some((h, m)) => (h, m),
        None => (digits, "00"),
    };
    let h: i16 = h_str.parse().ok()?;
    let m: i16 = m_str.parse().ok()?;
    if h > 14 || m >= 60 {
        return None;
    }
    // POSIX `IST-5:30` means UTC+05:30 (ahead of UTC).
    let total = -posix_sign * (h * 60 + m);
    (MIN_OFFSET..=MAX_OFFSET).contains(&total).then_some(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hours_parse_display_and_shift_across_weekends_and_offsets() {
        let h = Hours::read("mon-fri 9-17", 330).unwrap().unwrap();
        assert_eq!(h.to_string(), "mon-fri 9-17 +05:30");
        assert_eq!(Hours::decode("mon-fri 9-17 +05:30"), Some(h));
        assert_eq!(Hours::read("any", 330).unwrap(), None);
        assert_eq!(Hours::read("", 0).unwrap(), None);
        assert_eq!(
            Hours::read("9-17 UTC", 330).unwrap().unwrap().to_string(),
            "all 9-17 UTC"
        );
        assert_eq!(
            Hours::read("mon,wed,fri 8-12 -05:00", 0)
                .unwrap()
                .unwrap()
                .to_string(),
            "mon,wed,fri 8-12 -05:00"
        );
        for bad in [
            "mon-fri",
            "mon-fri 17-9",
            "mon-fri 9-25",
            "mon-fri 9-9",
            "funday 9-17",
            "mon-fri 9-17 +20:00",
        ] {
            assert!(Hours::read(bad, 0).is_err(), "{bad}");
        }

        // 2026-12-25 is Friday. 14:00 UTC + 6h = 20:00 UTC -> outside mon-fri 9-17 UTC -> Monday 2026-12-28 09:00 UTC!
        let utc_work = Hours::read("mon-fri 9-17 UTC", 0).unwrap().unwrap();
        let fri_14 = civil_to_unix(2026, 12, 25, 14, 0).unwrap();
        let fri_20 = civil_to_unix(2026, 12, 25, 20, 0).unwrap();
        let mon_09 = civil_to_unix(2026, 12, 28, 9, 0).unwrap();
        assert!(utc_work.allows(fri_14));
        assert!(!utc_work.allows(fri_20));
        assert_eq!(utc_work.next_at_or_after(fri_20), mon_09);
        // End hour 17:00 is exclusive.
        let fri_17 = civil_to_unix(2026, 12, 25, 17, 0).unwrap();
        assert!(!utc_work.allows(fri_17));
        assert_eq!(utc_work.next_at_or_after(fri_17), mon_09);
        // Earlier same allowed day shifts to 09:00 same day.
        let mon_07 = civil_to_unix(2026, 12, 28, 7, 0).unwrap();
        assert_eq!(utc_work.next_at_or_after(mon_07), mon_09);

        // With +05:30 offset: Monday 09:00 +05:30 is 03:30 UTC!
        let mon_0330_utc = civil_to_unix(2026, 12, 28, 3, 30).unwrap();
        assert!(h.allows(mon_0330_utc));
        assert!(!h.allows(mon_0330_utc - 60));
        assert_eq!(h.next_at_or_after(mon_0330_utc - 60), mon_0330_utc);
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

        // Synthetic DST zone: jumps from +01:00 to +02:00 at 2026-03-29 01:00 UTC (02:00 -> 03:00 local),
        // and falls back from +02:00 to +01:00 at 2026-10-25 01:00 UTC (03:00 -> 02:00 local).
        let dst = LocalZone {
            initial: 60,
            transitions: vec![
                (civil_to_unix(2026, 3, 29, 1, 0).unwrap() as i64, 120),
                (civil_to_unix(2026, 10, 25, 1, 0).unwrap() as i64, 60),
            ],
        };
        // Nonexistent spring-forward time 02:30 is refused.
        assert!(parse_moment("2026-03-29 02:30", &dst).is_err());
        // Fall-back overlap 02:30 picks the earlier (+02:00 -> 00:30 UTC) occurrence.
        let overlap = parse_moment("2026-10-25 02:30", &dst).unwrap();
        assert_eq!(when(overlap), "2026-10-25 00:30 UTC");
        for bad in ["2026-02-29 09:00", "2026-12-28", "2026-12-28 24:00", "soon"] {
            assert!(parse_moment(bad, &ist).is_err(), "{bad}");
        }
    }
}
