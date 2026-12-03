//! Wall-clock time for the clock and date faces.

use std::time::Duration;

/// A local date and time, down to the second.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalTime {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

impl LocalTime {
    /// The time now, from the platform.
    #[must_use]
    pub fn now() -> Self {
        crate::sys::local_time()
    }

    /// `HH:MM`, 24 hours: what the clock face shows.
    #[must_use]
    pub fn clock_text(&self) -> String {
        format!("{:02}:{:02}", self.hour, self.minute)
    }

    /// `DD/MM`: what the date face shows. Five characters is what a 95 px key holds
    /// at a legible size.
    #[must_use]
    pub fn date_text(&self) -> String {
        format!("{:02}/{:02}", self.day, self.month)
    }

    /// Time left before the minute changes, rounded up to whole seconds.
    #[must_use]
    pub fn until_next_minute(&self) -> Duration {
        Duration::from_secs(u64::from(60_u32.saturating_sub(self.second).max(1)))
    }

    /// UTC time from seconds since the Unix epoch. Used where no local-time call exists.
    #[must_use]
    #[cfg_attr(windows, allow(dead_code))]
    pub fn from_unix(seconds: i64) -> Self {
        let days = seconds.div_euclid(86_400);
        let rest = seconds.rem_euclid(86_400);
        // Days since 1970-01-01 to a civil date (Howard Hinnant's algorithm).
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let day_of_era = z.rem_euclid(146_097);
        let year_of_era =
            (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
        let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
        let month_part = (5 * day_of_year + 2) / 153;
        let day = day_of_year - (153 * month_part + 2) / 5 + 1;
        let month = if month_part < 10 {
            month_part + 3
        } else {
            month_part - 9
        };
        let year = year_of_era + era * 400 + i64::from(month <= 2);
        let small = |value: i64| u32::try_from(value).unwrap_or(0);
        Self {
            year: i32::try_from(year).unwrap_or(1970),
            month: small(month),
            day: small(day),
            hour: small(rest / 3_600),
            minute: small(rest % 3_600 / 60),
            second: small(rest % 60),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn faces_format_as_a_person_reads_them() {
        let time = LocalTime {
            year: 2026,
            month: 12,
            day: 3,
            hour: 7,
            minute: 5,
            second: 59,
        };
        assert_eq!(time.clock_text(), "07:05");
        assert_eq!(time.date_text(), "03/12");
        assert_eq!(time.until_next_minute(), Duration::from_secs(1));
    }

    #[test]
    fn unix_seconds_become_the_right_civil_time() {
        // 2000-02-29 12:34:56 UTC, a leap day.
        let time = LocalTime::from_unix(951_827_696);
        assert_eq!(
            (
                time.year,
                time.month,
                time.day,
                time.hour,
                time.minute,
                time.second
            ),
            (2000, 2, 29, 12, 34, 56)
        );
        let epoch = LocalTime::from_unix(0);
        assert_eq!((epoch.year, epoch.month, epoch.day), (1970, 1, 1));
    }
}
