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

/// Parses an S3 ISO-8601 UTC timestamp such as `2026-12-30T10:20:30.000Z` into Unix seconds.
pub fn parse_iso_utc(text: &str) -> Option<u64> {
    let text = text.trim();
    let rest = text
        .strip_suffix('Z')
        .or_else(|| text.strip_suffix('z'))
        .or_else(|| text.strip_suffix("+00:00"))?;
    let (date, time) = rest.split_once('T')?;
    let mut date_parts = date.split('-');
    let (year_text, month_text, day_text) =
        (date_parts.next()?, date_parts.next()?, date_parts.next()?);
    if date_parts.next().is_some()
        || year_text.len() != 4
        || month_text.len() != 2
        || day_text.len() != 2
    {
        return None;
    }
    let whole_time = match time.split_once('.') {
        Some((whole, fraction)) => {
            if fraction.is_empty() || !fraction.bytes().all(|it| it.is_ascii_digit()) {
                return None;
            }
            whole
        }
        None => time,
    };
    let mut time_parts = whole_time.split(':');
    let (hour_text, minute_text, second_text) =
        (time_parts.next()?, time_parts.next()?, time_parts.next()?);
    if time_parts.next().is_some()
        || hour_text.len() != 2
        || minute_text.len() != 2
        || second_text.len() != 2
    {
        return None;
    }
    let digits = |part: &str| part.bytes().all(|it| it.is_ascii_digit());
    if ![
        year_text,
        month_text,
        day_text,
        hour_text,
        minute_text,
        second_text,
    ]
    .into_iter()
    .all(digits)
    {
        return None;
    }
    let year: i32 = year_text.parse().ok()?;
    let month: u8 = month_text.parse().ok()?;
    let day: u8 = day_text.parse().ok()?;
    let hour: u8 = hour_text.parse().ok()?;
    let minute: u8 = minute_text.parse().ok()?;
    let second: u8 = second_text.parse().ok()?;
    if second > 59 {
        return None;
    }
    Some(civil_to_unix(year, month, day, hour, minute)? + u64::from(second))
}

/// Formats Unix seconds as an ISO-8601 UTC timestamp (`YYYY-MM-DDTHH:MM:SS.000Z`).
#[cfg(test)]
pub fn format_iso_utc(utc: u64) -> String {
    let (year, month, day, hour, minute, second) = unix_to_civil(utc);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.000Z")
}

/// Parses an HTTP `Last-Modified` date (`Wed, 21 Oct 2015 07:28:00 GMT`) into Unix seconds.
pub fn parse_http_date(text: &str) -> Option<u64> {
    let mut parts = text.split_whitespace();
    let _weekday = parts.next()?;
    let day_text = parts.next()?;
    let month_text = parts.next()?;
    let year_text = parts.next()?;
    let time_text = parts.next()?;
    let zone = parts.next()?;
    if parts.next().is_some()
        || !(zone.eq_ignore_ascii_case("GMT") || zone.eq_ignore_ascii_case("UTC"))
    {
        return None;
    }
    let month: u8 = match month_text.to_ascii_lowercase().as_str() {
        "jan" => 1,
        "feb" => 2,
        "mar" => 3,
        "apr" => 4,
        "may" => 5,
        "jun" => 6,
        "jul" => 7,
        "aug" => 8,
        "sep" => 9,
        "oct" => 10,
        "nov" => 11,
        "dec" => 12,
        _ => return None,
    };
    let mut time_parts = time_text.split(':');
    let (hour_text, minute_text, second_text) =
        (time_parts.next()?, time_parts.next()?, time_parts.next()?);
    if time_parts.next().is_some()
        || !(1..=2).contains(&day_text.len())
        || year_text.len() != 4
        || hour_text.len() != 2
        || minute_text.len() != 2
        || second_text.len() != 2
    {
        return None;
    }
    let digits = |part: &str| part.bytes().all(|it| it.is_ascii_digit());
    if ![day_text, year_text, hour_text, minute_text, second_text]
        .into_iter()
        .all(digits)
    {
        return None;
    }
    let year: i32 = year_text.parse().ok()?;
    let day: u8 = day_text.parse().ok()?;
    let hour: u8 = hour_text.parse().ok()?;
    let minute: u8 = minute_text.parse().ok()?;
    let second: u8 = second_text.parse().ok()?;
    if second > 59 {
        return None;
    }
    Some(civil_to_unix(year, month, day, hour, minute)? + u64::from(second))
}

#[cfg(test)]
/// Formats Unix seconds as an HTTP IMF-fixdate (`Thu, 01 Jan 1970 00:00:00 GMT`).
pub fn format_http_date(utc: u64) -> String {
    const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let (year, month, day, hour, minute, second) = unix_to_civil(utc);
    let weekday = WEEKDAYS[((utc / 86_400 + 4) % 7) as usize];
    let month_name = MONTHS[(month - 1) as usize];
    format!("{weekday}, {day:02} {month_name} {year:04} {hour:02}:{minute:02}:{second:02} GMT")
}

#[cfg(test)]
fn unix_to_civil(utc: u64) -> (i64, u64, u64, u64, u64, u64) {
    let days = (utc / 86_400) as i64 + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = (days - era * 146_097) as u64;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era as i64 + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    let year = year + i64::from(month <= 2);
    let seconds = utc % 86_400;
    let hour = seconds / 3_600;
    let minute = (seconds % 3_600) / 60;
    let second = seconds % 60;
    (year, month, day, hour, minute, second)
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
