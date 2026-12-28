//! Points in time, as the web client writes them.

use std::time::SystemTime;

use clowdermeet_protocol::UnixMillis;
use objc2::rc::Retained;
use objc2_foundation::{
    NSCalendar, NSCalendarIdentifierGregorian, NSCalendarUnit, NSDate, NSTimeZone,
};

/// By the clock of this Mac, and with the year if it is not this one.
pub fn date_and_time(at: UnixMillis) -> String {
    write(
        Local::from(at),
        Local::from(UnixMillis::from(SystemTime::now())).year,
    )
}

/// How many minutes the clock of this Mac was ahead of UTC then: for the times in a text that the server writes.
pub fn utc_offset(at: UnixMillis) -> i32 {
    let seconds = NSTimeZone::localTimeZone().secondsFromGMTForDate(&date(at));
    // Clocks that were set by the sun once were ahead by seconds too.
    i32::try_from(seconds / 60).unwrap_or(0)
}

fn date(at: UnixMillis) -> Retained<NSDate> {
    NSDate::dateWithTimeIntervalSince1970(at.0 as f64 / 1000.)
}

#[derive(Clone, Copy)]
struct Local {
    year: isize,
    month: isize,
    day: isize,
    hour: isize,
    minute: isize,
}

impl From<UnixMillis> for Local {
    fn from(at: UnixMillis) -> Self {
        // SAFETY: a constant of the framework.
        let gregorian = unsafe { NSCalendarIdentifierGregorian };
        // The person may have set another calendar, in which this year is a different number.
        let calendar = NSCalendar::calendarWithIdentifier(gregorian)
            .unwrap_or_else(NSCalendar::currentCalendar);
        let units = NSCalendarUnit::Year
            | NSCalendarUnit::Month
            | NSCalendarUnit::Day
            | NSCalendarUnit::Hour
            | NSCalendarUnit::Minute;
        let parts = calendar.components_fromDate(units, &date(at));
        Self {
            year: parts.year(),
            month: parts.month(),
            day: parts.day(),
            hour: parts.hour(),
            minute: parts.minute(),
        }
    }
}

fn write(at: Local, this_year: isize) -> String {
    let Local {
        year,
        month,
        day,
        hour,
        minute,
    } = at;
    let year = match year == this_year {
        true => String::new(),
        false => format!("{year}年"),
    };
    format!("{year}{month}月{day}日　{hour}:{minute:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_year_is_only_there_if_it_is_another_one() {
        let at = Local {
            year: 2026,
            month: 3,
            day: 9,
            hour: 8,
            minute: 5,
        };
        assert_eq!(write(at, 2026), "3月9日　8:05");
        assert_eq!(write(at, 2027), "2026年3月9日　8:05");
    }

    /// Wherever the Mac is, a day later is the next day at the same time, if no clock is changed in between.
    #[test]
    fn local_time_goes_on_like_the_clock() {
        let noon = UnixMillis(1_767_960_000_000);
        let first = Local::from(noon);
        let next = Local::from(UnixMillis(noon.0 + 24 * 60 * 60 * 1000));
        assert_eq!((first.year, first.month), (2026, 1));
        assert_eq!(next.day, first.day + 1);
        assert_eq!((next.hour, next.minute), (first.hour, first.minute));
    }

    /// Wherever the Mac is: with it, the time of UTC becomes the one that this Mac writes. In winter and in summer.
    #[test]
    fn the_offset_leads_from_utc_to_the_time_here() {
        for at in [UnixMillis(1_767_960_000_000), UnixMillis(1_783_598_400_000)] {
            let local = Local::from(at);
            let minutes = (at.0 / 60_000) as i64 + i64::from(utc_offset(at));
            let of_the_day = (local.hour * 60 + local.minute) as i64;
            assert_eq!(minutes.rem_euclid(24 * 60), of_the_day);
        }
    }
}
