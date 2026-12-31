use std::fmt;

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
            if !(MIN_OFFSET..=MAX_OFFSET).contains(&default_offset) {
                return Err(
                    "Your time zone offset is outside -12:00 to +14:00. Write an explicit offset such as `+08:00`"
                        .into(),
                );
            }
            default_offset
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
        let local = utc as i128 + i128::from(self.offset) * 60;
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
        let off = i128::from(self.offset) * 60;
        let local = utc as i128 + off;
        let day_num = local.div_euclid(86_400);
        let sec = local.rem_euclid(86_400);
        let weekday = (day_num + 3).rem_euclid(7) as u8;
        let start_sec = i128::from(self.start) * 3_600;
        if (self.days & (1 << weekday)) != 0 && sec < start_sec {
            return (day_num * 86_400 + start_sec - off).clamp(0, u64::MAX.into()) as u64;
        }
        for add in 1..=7i128 {
            let next_wd = (day_num + add + 3).rem_euclid(7) as u8;
            if (self.days & (1 << next_wd)) != 0 {
                return ((day_num + add) * 86_400 + start_sec - off).clamp(0, u64::MAX.into())
                    as u64;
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
        let fri_14 = 1798207200;
        let fri_20 = 1798228800;
        let mon_09 = 1798448400;
        assert!(utc_work.allows(fri_14));
        assert!(!utc_work.allows(fri_20));
        assert_eq!(utc_work.next_at_or_after(fri_20), mon_09);
        // End hour 17:00 is exclusive.
        let fri_17 = 1798218000;
        assert!(!utc_work.allows(fri_17));
        assert_eq!(utc_work.next_at_or_after(fri_17), mon_09);
        // Earlier same allowed day shifts to 09:00 same day.
        let mon_07 = 1798441200;
        assert_eq!(utc_work.next_at_or_after(mon_07), mon_09);

        // With +05:30 offset: Monday 09:00 +05:30 is 03:30 UTC!
        let mon_0330_utc = 1798428600;
        assert!(h.allows(mon_0330_utc));
        assert!(!h.allows(mon_0330_utc - 60));
        assert_eq!(h.next_at_or_after(mon_0330_utc - 60), mon_0330_utc);
    }
}
