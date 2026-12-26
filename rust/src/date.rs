//! Days and times as the Engine reads them.

/// Seconds since 1970 in UTC, and nanoseconds.
pub type Instant = (i64, u32);

const DAY: i64 = 86_400;

fn days_before(year: i64, month: i64, day: i64) -> i64 {
    // Counted from 1 March, so the leap day comes last.
    let (year, month) = if month > 2 {
        (year, month - 3)
    } else {
        (year - 1, month + 9)
    };
    let leaps = year.div_euclid(4) - year.div_euclid(100) + year.div_euclid(400);
    365 * year + leaps + (153 * month + 2) / 5 + day - 719_469
}

fn digits(text: &str, from: usize, to: usize) -> Option<i64> {
    let part = text.get(from..to)?;
    let whole = part.bytes().all(|b| b.is_ascii_digit());
    whole.then(|| part.parse().ok()).flatten()
}

/// Days since 1970 of a real day written as `YYYY-MM-DD`.
fn day_number(text: &str) -> Option<i64> {
    let (year, month, day) = (
        digits(text, 0, 4)?,
        digits(text, 5, 7)?,
        digits(text, 8, 10)?,
    );
    let written = text.len() == 10 && &text[4..5] == "-" && &text[7..8] == "-";
    if !written || year == 0 || !(1..=12).contains(&month) || day == 0 {
        return None;
    }
    let next = match month {
        12 => days_before(year + 1, 1, 1),
        _ => days_before(year, month + 1, 1),
    };
    let number = days_before(year, month, day);
    (number < next).then_some(number)
}

pub fn is_day(text: &str) -> bool {
    day_number(text).is_some()
}

fn written(day: i64) -> String {
    // Never later than the real year, on either side of 1970.
    let mut year = 1970 + day.div_euclid(if day < 0 { 365 } else { 366 });
    while days_before(year + 1, 1, 1) <= day {
        year += 1;
    }
    let month = (1..=12).rfind(|month| days_before(year, *month, 1) <= day);
    let month = month.unwrap_or(1);
    let day = day - days_before(year, month, 1) + 1;
    format!("{year:04}-{month:02}-{day:02}")
}

pub fn next_day(text: &str) -> Option<String> {
    day_number(text).map(|day| written(day + 1))
}

/// A time written as `YYYY-MM-DDTHH:MM:SS+HH:MM`, with up to nine decimals.
pub fn instant(text: &str) -> Option<Instant> {
    let day = day_number(text.get(..10)?)?;
    let clock = text.get(10..19)?;
    let (hour, minute, second) = (
        digits(clock, 1, 3)?,
        digits(clock, 4, 6)?,
        digits(clock, 7, 9)?,
    );
    let rest = &text[19..];
    let zone = rest.len().checked_sub(6)?;
    let (decimals, offset) = (rest.get(..zone)?, rest.get(zone..)?);
    let (ahead, minutes) = (digits(offset, 1, 3)?, digits(offset, 4, 6)?);
    let nanoseconds = match decimals.strip_prefix('.') {
        None => decimals.is_empty().then_some(0)?,
        Some(decimals) if (1..=9).contains(&decimals.len()) => {
            digits(decimals, 0, decimals.len())? * 10i64.pow(9 - decimals.len() as u32)
        }
        Some(_) => return None,
    };
    let marks = clock.starts_with('T') && &clock[3..4] == ":" && &clock[6..7] == ":";
    let sign = match &offset[..1] {
        "+" => 1,
        "-" => -1,
        _ => return None,
    };
    let real = hour < 24 && minute < 60 && second < 60 && ahead < 24 && minutes < 60;
    if !marks || &offset[3..4] != ":" || !real {
        return None;
    }
    let here = day * DAY + hour * 3600 + minute * 60 + second;
    Some((
        here - sign * (ahead * 3600 + minutes * 60),
        nanoseconds as u32,
    ))
}

/// The clock the Engine's days run on, in seconds ahead of UTC.
pub fn amsterdam_offset(second: i64) -> i64 {
    let year = written(second.div_euclid(DAY))[..4].parse().unwrap_or(1970);
    let last_sunday = |month| {
        let last = days_before(year, month, 31);
        // 1970-01-01 was a Thursday.
        (last - (last + 4).rem_euclid(7)) * DAY + 3600
    };
    match (last_sunday(3)..last_sunday(10)).contains(&second) {
        true => 7200,
        false => 3600,
    }
}

pub fn amsterdam_day((second, _): Instant) -> String {
    written((second + amsterdam_offset(second)).div_euclid(DAY))
}

/// The last moment of a day in Amsterdam, `None` before the first day the Engine can ask about.
pub fn end_of_day(day: &str) -> Option<Instant> {
    let number = day_number(day).filter(|_| day >= "1996-01-01")?;
    let noon = number * DAY + DAY / 2;
    Some((noon + DAY / 2 - 1 - amsterdam_offset(noon), 999_999_999))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The expected days and seconds come from Python's zoneinfo.
    #[test]
    fn days_run_on_amsterdam_time() {
        for (time, day) in [
            ("2024-03-31T00:59:59+00:00", "2024-03-31"),
            ("2023-12-31T23:30:00+00:00", "2024-01-01"),
            ("2024-06-30T21:59:59+00:00", "2024-06-30"),
            ("2024-06-30T22:00:00+00:00", "2024-07-01"),
            ("2024-10-27T22:59:59+00:00", "2024-10-27"),
            ("2024-10-27T23:00:00+00:00", "2024-10-28"),
            ("2024-02-29T23:30:00-05:00", "2024-03-01"),
        ] {
            assert_eq!(amsterdam_day(instant(time).unwrap()), day, "{time}");
        }
        for (day, second) in [
            ("2024-03-30", 1_711_839_599),
            ("2024-03-31", 1_711_922_399),
            ("2024-10-27", 1_730_069_999),
            ("2024-12-31", 1_735_685_999),
        ] {
            assert_eq!(end_of_day(day), Some((second, 999_999_999)), "{day}");
        }
    }

    #[test]
    fn only_real_days_and_times_count() {
        for (day, real) in [
            ("2024-02-29", true),
            ("2023-02-29", false),
            ("2100-02-29", false),
            ("2024-13-01", false),
        ] {
            assert_eq!(is_day(day), real, "{day}");
        }
        for time in [
            "2024-01-01",
            "2024-01-01T24:00:00+00:00",
            "2024-01-01T00:00:00Z",
            "2024-01-01T00:00:00.+00:00",
        ] {
            assert_eq!(instant(time), None, "{time}");
        }
        assert_eq!(
            instant("1970-01-01T01:00:00.5+01:00"),
            Some((0, 500_000_000))
        );
    }
}
