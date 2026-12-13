//! Injectable wall clock, so time-dependent code (age, captcha token expiry, rate limits) is testable.

use std::sync::{LazyLock, Mutex, PoisonError};

use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};

/// Name of the time zone the site lives in (age, Discord timestamps).
pub const PRAGUE_TZ_NAME: &str = "Europe/Prague";

/// `Europe/Prague` from the tz database bundled into the binary (jiff feature `tzdb-bundle-always`), so the
/// distroless image needs no tzdata.
static PRAGUE: LazyLock<TimeZone> = LazyLock::new(|| {
    TimeZone::get(PRAGUE_TZ_NAME).unwrap_or_else(|err| {
        // Cannot happen with the bundled database; a test guards it. Never panic in production code.
        tracing::error!(error = %err, "time zone Europe/Prague not found, falling back to UTC");
        TimeZone::UTC
    })
});

/// The `Europe/Prague` time zone.
#[must_use]
pub fn prague() -> &'static TimeZone {
    &PRAGUE
}

/// Source of the current time.
pub trait Clock: Send + Sync {
    /// The current instant.
    fn now(&self) -> Timestamp;
}

/// The real system clock.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Timestamp {
        Timestamp::now()
    }
}

/// A clock that returns a fixed instant until it is moved with [`FixedClock::set`] or [`FixedClock::advance`].
/// Meant for tests.
#[derive(Debug)]
pub struct FixedClock {
    now: Mutex<Timestamp>,
}

impl FixedClock {
    /// A clock frozen at `now`.
    #[must_use]
    pub fn new(now: Timestamp) -> Self {
        Self {
            now: Mutex::new(now),
        }
    }

    /// Moves the clock to `now`.
    pub fn set(&self, now: Timestamp) {
        *self.now.lock().unwrap_or_else(PoisonError::into_inner) = now;
    }

    /// Moves the clock by `by` (may be negative). Saturates at the limits of [`Timestamp`].
    pub fn advance(&self, by: SignedDuration) {
        let mut now = self.now.lock().unwrap_or_else(PoisonError::into_inner);
        *now = now.saturating_add(by).unwrap_or(*now);
    }
}

impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        *self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn prague_comes_from_the_bundled_tzdb() {
        assert_eq!(prague().iana_name(), Some(PRAGUE_TZ_NAME));
        let ts: Timestamp = "2026-07-01T12:00:00Z".parse().unwrap();
        // CEST = UTC+2 in summer, CET = UTC+1 in winter.
        assert_eq!(prague().to_offset(ts).seconds(), 2 * 3600);
        let ts: Timestamp = "2026-01-01T12:00:00Z".parse().unwrap();
        assert_eq!(prague().to_offset(ts).seconds(), 3600);
    }

    #[test]
    fn fixed_clock_is_fixed_until_moved() {
        let start: Timestamp = "2026-04-20T22:30:00Z".parse().unwrap();
        let clock = FixedClock::new(start);
        assert_eq!(clock.now(), start);
        assert_eq!(clock.now(), start);

        clock.advance(SignedDuration::from_secs(90));
        assert_eq!(clock.now(), "2026-04-20T22:31:30Z".parse().unwrap());
        clock.advance(SignedDuration::from_secs(-30));
        assert_eq!(clock.now(), "2026-04-20T22:31:00Z".parse().unwrap());

        clock.set(start);
        assert_eq!(clock.now(), start);
    }

    #[test]
    fn system_clock_is_close_to_now() {
        let before = Timestamp::now();
        let now = SystemClock.now();
        assert!(now >= before);
        assert!(now.duration_since(before) < SignedDuration::from_secs(5));
    }

    #[test]
    fn clock_is_object_safe_and_shareable() {
        let clock: std::sync::Arc<dyn Clock> = std::sync::Arc::new(SystemClock);
        let _ = clock.now();
    }
}
