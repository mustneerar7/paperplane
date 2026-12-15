//! Dates as the lists and messages show them, in the Mac's time zone.

use jiff::ZonedDateTime;
use jiff::tz::TimeZone;
use paperplane_core::Timestamp;

/// The time for today, else the day, with the year only when it is another one.
pub(crate) fn short(date: Timestamp, now: &ZonedDateTime) -> String {
    let Some(date) = zoned(date, now.time_zone().clone()) else {
        return String::new();
    };
    let format = if date.date() == now.date() {
        "%H:%M"
    } else if date.year() == now.year() {
        "%-d %b"
    } else {
        "%-d %b %Y"
    };
    date.strftime(format).to_string()
}

pub(crate) fn full(date: Timestamp) -> String {
    zoned(date, TimeZone::system())
        .map(|date| date.strftime("%-d %b %Y, %H:%M").to_string())
        .unwrap_or_default()
}

// `None` for a date thousands of years away, which only broken mail has.
fn zoned(date: Timestamp, zone: TimeZone) -> Option<ZonedDateTime> {
    let date = jiff::Timestamp::from_millisecond(date.as_millis()).ok()?;
    Some(date.to_zoned_datetime(zone))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nearer_dates_are_shorter() {
        let at = |s: &str| s.parse::<ZonedDateTime>().unwrap();
        let now = at("2026-12-16T09:00+05:00[+05:00]");
        for (date, expected) in [
            ("2026-12-16T00:05+05:00[+05:00]", "00:05"),
            // Still the 15th in UTC, but today here.
            ("2026-12-15T20:30+00:00[UTC]", "01:30"),
            ("2026-12-15T23:59+05:00[+05:00]", "15 Dec"),
            ("2025-01-02T10:00+05:00[+05:00]", "2 Jan 2025"),
        ] {
            let date = Timestamp::from_millis(at(date).timestamp().as_millisecond());
            assert_eq!(short(date, &now), expected);
        }
        assert_eq!(short(Timestamp::from_millis(i64::MAX), &now), "");
    }
}
