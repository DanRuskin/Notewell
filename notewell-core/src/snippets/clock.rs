//! The local date and time a snippet's date variables read (`CURRENT_YEAR`, `CURRENT_HOUR`,
//! `CURRENT_TIMEZONE_OFFSET`, …), as a validated plain value.
//!
//! The core has no clock of its own beyond UTC: the shells know the local time zone and hand
//! over a [`LocalDateTime`] through `Platform::local_date_time` (the native shell from the OS
//! offset, the browser from `Date`, tests a fixed value). Every shell only needs the Unix time
//! and the offset from UTC; [`LocalDateTime::from_unix_seconds`] works out the calendar fields
//! with the proleptic Gregorian calendar (Howard Hinnant's `civil_from_days`), so all of them
//! agree on what a given instant reads as. The English month and day names live here too, as
//! VS Code's `CURRENT_MONTH_NAME` and `CURRENT_DAY_NAME` are English whatever the locale.

/// The earliest year a [`LocalDateTime`] holds (years print as plain decimal numbers, and
/// `CURRENT_YEAR_SHORT` takes their last two digits).
pub const MIN_YEAR: i32 = 1;
/// The latest year a [`LocalDateTime`] holds.
pub const MAX_YEAR: i32 = 9999;
/// The largest offset from UTC accepted, in minutes either way (real zones stay within 14
/// hours; 18 is the bound most date libraries use).
pub const MAX_UTC_OFFSET_MINUTES: i32 = 18 * 60;

const SECONDS_PER_DAY: i64 = 86_400;

const MONTH_NAMES: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

const DAY_NAMES: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];

/// A wall-clock date and time in some time zone, with the instant it names. The fields are
/// private so that only consistent values exist: the calendar fields are a real date and time,
/// the weekday is that date's, and `unix_seconds` is that wall-clock time at the offset.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LocalDateTime {
    year: i32,
    month: u8,
    day: u8,
    weekday: u8,
    hour: u8,
    minute: u8,
    second: u8,
    unix_seconds: i64,
    utc_offset_minutes: i32,
}

/// The Unix epoch in UTC, what [`LocalDateTime::utc_now`] falls back to if the system clock
/// reads outside the supported years.
const EPOCH: LocalDateTime = LocalDateTime {
    year: 1970,
    month: 1,
    day: 1,
    weekday: 4,
    hour: 0,
    minute: 0,
    second: 0,
    unix_seconds: 0,
    utc_offset_minutes: 0,
};

impl LocalDateTime {
    /// The wall-clock time `year-month-day hour:minute:second` at `utc_offset_minutes` east of
    /// UTC (`-480` for UTC-08:00); `None` unless it is a real date and time (no leap seconds)
    /// within [`MIN_YEAR`]..=[`MAX_YEAR`] and the offset within [`MAX_UTC_OFFSET_MINUTES`].
    pub fn new(
        year: i32,
        month: u8,
        day: u8,
        hour: u8,
        minute: u8,
        second: u8,
        utc_offset_minutes: i32,
    ) -> Option<LocalDateTime> {
        let valid = (MIN_YEAR..=MAX_YEAR).contains(&year)
            && (1..=12).contains(&month)
            && day >= 1
            && day <= days_in_month(year, month)
            && hour < 24
            && minute < 60
            && second < 60
            && utc_offset_minutes.unsigned_abs() <= MAX_UTC_OFFSET_MINUTES.unsigned_abs();
        if !valid {
            return None;
        }
        let days = days_from_civil(i64::from(year), i64::from(month), i64::from(day));
        let local = days * SECONDS_PER_DAY
            + i64::from(hour) * 3600
            + i64::from(minute) * 60
            + i64::from(second);
        Some(LocalDateTime {
            year,
            month,
            day,
            weekday: weekday_of(days),
            hour,
            minute,
            second,
            unix_seconds: local - i64::from(utc_offset_minutes) * 60,
            utc_offset_minutes,
        })
    }

    /// The instant `unix_seconds` (seconds since 1970-01-01 00:00 UTC) as read on a clock
    /// `utc_offset_minutes` east of UTC; `None` outside the supported years or offsets.
    pub fn from_unix_seconds(unix_seconds: i64, utc_offset_minutes: i32) -> Option<LocalDateTime> {
        if utc_offset_minutes.unsigned_abs() > MAX_UTC_OFFSET_MINUTES.unsigned_abs() {
            return None;
        }
        let local = unix_seconds.checked_add(i64::from(utc_offset_minutes) * 60)?;
        let days = local.div_euclid(SECONDS_PER_DAY);
        // Far outside the supported years: refuse before the calendar arithmetic.
        if days.abs() > 4_000_000 {
            return None;
        }
        let of_day = local.rem_euclid(SECONDS_PER_DAY);
        let (year, month, day) = civil_from_days(days);
        let year = i32::try_from(year).ok()?;
        if !(MIN_YEAR..=MAX_YEAR).contains(&year) {
            return None;
        }
        Some(LocalDateTime {
            year,
            month,
            day,
            weekday: weekday_of(days),
            hour: (of_day / 3600) as u8,
            minute: (of_day / 60 % 60) as u8,
            second: (of_day % 60) as u8,
            unix_seconds,
            utc_offset_minutes,
        })
    }

    /// Now, in UTC: what a platform that does not know the local time zone reports (the
    /// default of `Platform::local_date_time`). Reads `web_time::SystemTime`, which works in
    /// the browser too; a clock outside the supported years reads as the Unix epoch.
    pub fn utc_now() -> LocalDateTime {
        let seconds = match web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH) {
            Ok(after) => i64::try_from(after.as_secs()).unwrap_or(i64::MAX),
            Err(before) => -i64::try_from(before.duration().as_secs()).unwrap_or(i64::MAX),
        };
        LocalDateTime::from_unix_seconds(seconds, 0).unwrap_or(EPOCH)
    }

    /// The year, [`MIN_YEAR`]..=[`MAX_YEAR`].
    pub fn year(&self) -> i32 {
        self.year
    }

    /// The month, 1 (January) to 12.
    pub fn month(&self) -> u8 {
        self.month
    }

    /// The day of the month, from 1.
    pub fn day(&self) -> u8 {
        self.day
    }

    /// The day of the week, 0 (Sunday) to 6 (Saturday), as JavaScript's `getDay`.
    pub fn weekday(&self) -> u8 {
        self.weekday
    }

    /// The hour, 0 to 23.
    pub fn hour(&self) -> u8 {
        self.hour
    }

    /// The minute, 0 to 59.
    pub fn minute(&self) -> u8 {
        self.minute
    }

    /// The second, 0 to 59.
    pub fn second(&self) -> u8 {
        self.second
    }

    /// The instant, in seconds since 1970-01-01 00:00 UTC.
    pub fn unix_seconds(&self) -> i64 {
        self.unix_seconds
    }

    /// How far the clock is east of UTC, in minutes (`-480` for UTC-08:00).
    pub fn utc_offset_minutes(&self) -> i32 {
        self.utc_offset_minutes
    }

    /// The month's English name (`December`).
    pub fn month_name(&self) -> &'static str {
        MONTH_NAMES[usize::from(self.month - 1)]
    }

    /// The month's three-letter English name (`Dec`).
    pub fn month_name_short(&self) -> &'static str {
        &self.month_name()[..3]
    }

    /// The weekday's English name (`Monday`).
    pub fn day_name(&self) -> &'static str {
        DAY_NAMES[usize::from(self.weekday)]
    }

    /// The weekday's three-letter English name (`Mon`).
    pub fn day_name_short(&self) -> &'static str {
        &self.day_name()[..3]
    }
}

fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn days_in_month(year: i32, month: u8) -> u8 {
    match month {
        2 if is_leap_year(year) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// 0 for Sunday; 1970-01-01 (day 0) was a Thursday.
fn weekday_of(days_since_epoch: i64) -> u8 {
    (days_since_epoch + 4).rem_euclid(7) as u8
}

/// Days since 1970-01-01 of a proleptic Gregorian date (Hinnant's `days_from_civil`).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let month_from_march = if month > 2 { month - 3 } else { month + 9 };
    let day_of_year = (153 * month_from_march + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// The proleptic Gregorian date of a day count since 1970-01-01 (Hinnant's `civil_from_days`).
fn civil_from_days(days: i64) -> (i64, u8, u8) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_from_march = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * month_from_march + 2) / 5 + 1) as u8;
    let month = if month_from_march < 10 {
        month_from_march + 3
    } else {
        month_from_march - 9
    } as u8;
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_round_trip_through_the_calendar() {
        for days in (-800_000..800_000).step_by(997) {
            let (y, m, d) = civil_from_days(days);
            assert_eq!(days_from_civil(y, i64::from(m), i64::from(d)), days);
        }
        assert_eq!(civil_from_days(0), (1970, 1, 1));
    }

    #[test]
    fn the_epoch_constant_is_the_epoch() {
        assert_eq!(LocalDateTime::from_unix_seconds(0, 0), Some(EPOCH));
    }
}
