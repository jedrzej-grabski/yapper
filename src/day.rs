//! Where one day ends and the next begins.
//!
//! Nobody's workday ends at midnight. A yap logged at 00:12 belongs to the
//! evening it came from, not to tomorrow — so the boundary between days sits at
//! [`ROLLOVER_HOUR`] instead. Anything that buckets a moment into a day goes
//! through here, so that the feed, the log files and the summary all agree on
//! what "today" means.

use chrono::{DateTime, Local, NaiveDate, Timelike};

/// Work before this hour counts towards the previous day. Late enough to cover
/// a long night, early enough that an actual morning start lands on its own day.
pub const ROLLOVER_HOUR: u32 = 5;

/// The workday a moment belongs to.
pub fn workday(at: DateTime<Local>) -> NaiveDate {
    let date = at.date_naive();
    if at.hour() < ROLLOVER_HOUR {
        date.pred_opt().unwrap_or(date)
    } else {
        date
    }
}

/// The workday happening right now.
pub fn today() -> NaiveDate {
    workday(Local::now())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn at(day: u32, hour: u32, minute: u32) -> DateTime<Local> {
        Local
            .with_ymd_and_hms(2026, 8, day, hour, minute, 0)
            .single()
            .expect("a real local time")
    }

    #[test]
    fn an_evening_belongs_to_its_own_date() {
        assert_eq!(workday(at(3, 23, 59)), NaiveDate::from_ymd_opt(2026, 8, 3).unwrap());
    }

    #[test]
    fn the_small_hours_belong_to_the_evening_before() {
        assert_eq!(workday(at(4, 0, 12)), NaiveDate::from_ymd_opt(2026, 8, 3).unwrap());
        assert_eq!(workday(at(4, 4, 59)), NaiveDate::from_ymd_opt(2026, 8, 3).unwrap());
    }

    #[test]
    fn the_rollover_hour_starts_the_new_day() {
        assert_eq!(workday(at(4, 5, 0)), NaiveDate::from_ymd_opt(2026, 8, 4).unwrap());
        assert_eq!(workday(at(4, 9, 30)), NaiveDate::from_ymd_opt(2026, 8, 4).unwrap());
    }
}
