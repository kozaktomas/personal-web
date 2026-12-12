//! Tomáš's age and years of experience, shown in the sidebar of every page (port of the original site's age calculator).

use jiff::civil::{Date, date};

use crate::clock::{self, Clock};

/// Date of birth.
pub const BIRTH_DATE: Date = date(1991, 4, 21);

/// Age at which the experience count starts.
const EXPERIENCE_START_AGE: i16 = 18;

/// Whole years between [`BIRTH_DATE`] and `on` (the birthday itself counts as the new year).
///
/// Negative for dates before the first birthday, which never happens on the site.
#[must_use]
pub fn age_on(on: Date) -> i16 {
    let years = on.year() - BIRTH_DATE.year();
    if (on.month(), on.day()) < (BIRTH_DATE.month(), BIRTH_DATE.day()) {
        years - 1
    } else {
        years
    }
}

/// The age today, where "today" is the current date in Europe/Prague.
#[must_use]
pub fn age_now(clock: &dyn Clock) -> i16 {
    age_on(clock::prague().to_datetime(clock.now()).date())
}

/// Years of experience shown next to the age: `age - 18`.
#[must_use]
pub fn experience_years(age: i16) -> i16 {
    age - EXPERIENCE_START_AGE
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use crate::clock::FixedClock;

    #[test]
    fn age_on_known_dates() {
        // The first three come from the original site's unit tests (git history at 29c0a25).
        assert_eq!(age_on(date(2001, 5, 1)), 10);
        assert_eq!(age_on(date(2011, 5, 1)), 20);
        assert_eq!(age_on(date(2021, 1, 1)), 29);
        assert_eq!(age_on(date(2026, 4, 20)), 34);
        assert_eq!(age_on(date(2026, 4, 21)), 35);
        assert_eq!(age_on(date(2026, 4, 22)), 35);
        assert_eq!(age_on(date(2026, 12, 31)), 35);
        assert_eq!(age_on(BIRTH_DATE), 0);
    }

    #[test]
    fn experience_is_age_minus_18() {
        assert_eq!(experience_years(35), 17);
        assert_eq!(experience_years(18), 0);
    }

    #[test]
    fn age_now_uses_the_prague_date() {
        // 22:30 UTC on the 20th is already 00:30 on the 21st (the birthday) in Prague (CEST, UTC+2).
        let clock = FixedClock::new("2026-04-20T22:30:00Z".parse().unwrap());
        assert_eq!(age_now(&clock), 35);
        // One hour earlier it is still the 20th in Prague.
        clock.set("2026-04-20T21:30:00Z".parse().unwrap());
        assert_eq!(age_now(&clock), 34);
    }
}
