//! Fixed-window rate limiting with an injectable clock (design §8.3).
//!
//! [`FixedWindowLimiter`] counts requests per key in fixed windows: the first request of a key opens a window of
//! `window` length, up to `limit` requests are allowed in it, every further one is denied with the seconds until
//! the window ends. The map is memory bounded: expired windows are purged at most once per
//! [`PURGE_INTERVAL`], and once it holds [`MAX_KEYS`] keys a **new** key is denied (known keys keep working).
//!
//! [`RateLimits`] holds the two limiters of the contact API: per client IP (5 / 15 min) and global (60 / 1 h,
//! a single-key limiter keyed by `()`).

use std::collections::HashMap;
use std::fmt;
use std::hash::Hash;
use std::net::IpAddr;
use std::sync::{Arc, Mutex, PoisonError};

use jiff::{SignedDuration, Timestamp};

use crate::clock::Clock;

/// Requests per client IP and window (design §8.3).
pub const PER_IP_LIMIT: u32 = 5;
/// Window of the per-IP limiter: 15 minutes.
pub const PER_IP_WINDOW: SignedDuration = SignedDuration::from_secs(15 * 60);
/// Requests in total per window (design §8.3).
pub const GLOBAL_LIMIT: u32 = 60;
/// Window of the global limiter: 1 hour.
pub const GLOBAL_WINDOW: SignedDuration = SignedDuration::from_secs(60 * 60);
/// Expired windows are purged at most this often.
pub const PURGE_INTERVAL: SignedDuration = SignedDuration::from_secs(60);
/// Maximum number of keys a limiter tracks; beyond it a new key is denied.
pub const MAX_KEYS: usize = 10_000;

/// Result of [`FixedWindowLimiter::check`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Decision {
    /// `true` when the request may proceed (it has been counted).
    pub allowed: bool,
    /// When denied: whole seconds (at least 1) until a retry can succeed, for `Retry-After`. `0` when allowed.
    pub retry_after_secs: u64,
}

impl Decision {
    const ALLOW: Self = Self {
        allowed: true,
        retry_after_secs: 0,
    };

    fn deny(wait: SignedDuration) -> Self {
        Self {
            allowed: false,
            retry_after_secs: ceil_secs(wait),
        }
    }
}

/// One key's window: when it started and how many requests it has counted.
#[derive(Debug, Clone, Copy)]
struct Window {
    start: Timestamp,
    count: u32,
}

#[derive(Debug)]
struct Inner<K> {
    windows: HashMap<K, Window>,
    last_purge: Option<Timestamp>,
}

/// A keyed fixed-window counter: at most `limit` requests per key in each `window`.
pub struct FixedWindowLimiter<K> {
    limit: u32,
    window: SignedDuration,
    max_keys: usize,
    clock: Arc<dyn Clock>,
    inner: Mutex<Inner<K>>,
}

impl<K: Hash + Eq + Clone> FixedWindowLimiter<K> {
    /// A limiter allowing `limit` requests per key in each `window`, tracking at most [`MAX_KEYS`] keys.
    #[must_use]
    pub fn new(limit: u32, window: SignedDuration, clock: Arc<dyn Clock>) -> Self {
        Self::with_max_keys(limit, window, MAX_KEYS, clock)
    }

    /// Like [`FixedWindowLimiter::new`] with a custom key cap.
    #[must_use]
    pub fn with_max_keys(
        limit: u32,
        window: SignedDuration,
        max_keys: usize,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            limit,
            window,
            max_keys,
            clock,
            inner: Mutex::new(Inner {
                windows: HashMap::new(),
                last_purge: None,
            }),
        }
    }

    /// Counts a request for `key` and decides whether it may proceed. A denied request is not counted.
    pub fn check(&self, key: &K) -> Decision {
        let now = self.clock.now();
        let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        self.maybe_purge(&mut inner, now);

        if let Some(window) = inner.windows.get_mut(key) {
            let ends = window.start.saturating_add(self.window).unwrap_or(now);
            if ends <= now {
                // The previous window is over: start a new one with this request.
                *window = Window {
                    start: now,
                    count: 1,
                };
                return Decision::ALLOW;
            }
            if window.count >= self.limit {
                return Decision::deny(ends.duration_since(now));
            }
            window.count += 1;
            return Decision::ALLOW;
        }

        if inner.windows.len() >= self.max_keys {
            // Full: deny until a slot can be freed, i.e. the earliest window has ended and a purge may run.
            let earliest_end = inner
                .windows
                .values()
                .map(|w| w.start.saturating_add(self.window).unwrap_or(now))
                .min()
                .unwrap_or(now);
            let next_purge = inner
                .last_purge
                .and_then(|t| t.saturating_add(PURGE_INTERVAL).ok())
                .unwrap_or(now);
            return Decision::deny(earliest_end.max(next_purge).duration_since(now));
        }
        if self.limit == 0 {
            return Decision::deny(self.window);
        }
        inner.windows.insert(
            key.clone(),
            Window {
                start: now,
                count: 1,
            },
        );
        Decision::ALLOW
    }

    /// Takes back one request counted for `key` by an allowed [`FixedWindowLimiter::check`] (used when a later
    /// limiter denies the request, so a denied request does not use up this limiter). No-op for an unknown key.
    pub fn refund(&self, key: &K) {
        let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(window) = inner.windows.get_mut(key) {
            window.count = window.count.saturating_sub(1);
        }
    }

    /// Number of keys currently tracked (including expired windows not purged yet).
    #[must_use]
    pub fn len(&self) -> usize {
        self.inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .windows
            .len()
    }

    /// `true` when no key is tracked.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Drops expired windows, at most once per [`PURGE_INTERVAL`].
    fn maybe_purge(&self, inner: &mut Inner<K>, now: Timestamp) {
        let due = inner.last_purge.is_none_or(|last| {
            last.saturating_add(PURGE_INTERVAL)
                .is_ok_and(|next| next <= now)
        });
        if !due {
            return;
        }
        let window = self.window;
        inner
            .windows
            .retain(|_, w| w.start.saturating_add(window).is_ok_and(|end| end > now));
        inner.last_purge = Some(now);
    }
}

impl<K> fmt::Debug for FixedWindowLimiter<K> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let keys = self
            .inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .windows
            .len();
        f.debug_struct("FixedWindowLimiter")
            .field("limit", &self.limit)
            .field("window_secs", &self.window.as_secs())
            .field("max_keys", &self.max_keys)
            .field("keys", &keys)
            .finish_non_exhaustive()
    }
}

/// The two limiters of the contact API (design §8.3).
#[derive(Debug)]
pub struct RateLimits {
    /// Per client IP (IPv6 keyed by its /64 prefix, see [`crate::client_ip::rate_limit_key`]): 5 / 15 min.
    pub per_ip: FixedWindowLimiter<IpAddr>,
    /// Everybody together: 60 / 1 h.
    pub global: FixedWindowLimiter<()>,
}

impl RateLimits {
    /// The limits of design §8.3 on `clock`.
    #[must_use]
    pub fn new(clock: &Arc<dyn Clock>) -> Self {
        Self {
            per_ip: FixedWindowLimiter::new(PER_IP_LIMIT, PER_IP_WINDOW, Arc::clone(clock)),
            global: FixedWindowLimiter::new(GLOBAL_LIMIT, GLOBAL_WINDOW, Arc::clone(clock)),
        }
    }

    /// Checks the global limit first, then the per-IP one for `key` (skipped when the client IP is unknown).
    ///
    /// A request denied by the per-IP limiter is refunded to the global one, so a single client hammering the
    /// form cannot use up the global budget of everybody else.
    pub fn check(&self, key: Option<IpAddr>) -> Decision {
        let global = self.global.check(&());
        if !global.allowed {
            return global;
        }
        let Some(key) = key else {
            return global;
        };
        let per_ip = self.per_ip.check(&key);
        if !per_ip.allowed {
            self.global.refund(&());
        }
        per_ip
    }
}

/// Whole seconds of `d`, rounded up, at least 1.
fn ceil_secs(d: SignedDuration) -> u64 {
    let secs = d.as_secs() + i64::from(d.subsec_nanos() > 0);
    u64::try_from(secs).unwrap_or(0).max(1)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use crate::clock::FixedClock;

    use super::*;

    const START: &str = "2026-12-10T12:00:00Z";

    fn clock() -> Arc<FixedClock> {
        Arc::new(FixedClock::new(START.parse().unwrap()))
    }

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    fn per_ip(clock: &Arc<FixedClock>) -> FixedWindowLimiter<IpAddr> {
        FixedWindowLimiter::new(PER_IP_LIMIT, PER_IP_WINDOW, clock.clone())
    }

    #[test]
    fn five_allowed_then_denied_until_the_window_passes() {
        let clock = clock();
        let limiter = per_ip(&clock);
        let key = ip("192.0.2.1");
        for i in 0..5 {
            assert_eq!(limiter.check(&key), Decision::ALLOW, "request {i}");
            clock.advance(SignedDuration::from_secs(10));
        }
        let denied = limiter.check(&key);
        assert!(!denied.allowed);
        // The window opened 50 s ago.
        assert_eq!(denied.retry_after_secs, 900 - 50);
        assert!(denied.retry_after_secs <= 900);

        // Just before the end: still denied, retry in 1 s.
        clock.advance(SignedDuration::from_secs(849));
        assert_eq!(limiter.check(&key).retry_after_secs, 1);
        // Window over: allowed again, with a fresh budget of 5.
        clock.advance(SignedDuration::from_secs(1));
        for _ in 0..5 {
            assert!(limiter.check(&key).allowed);
        }
        assert!(!limiter.check(&key).allowed);
    }

    #[test]
    fn retry_after_rounds_up() {
        let clock = clock();
        let limiter = FixedWindowLimiter::new(1, PER_IP_WINDOW, clock.clone());
        assert!(limiter.check(&()).allowed);
        clock.advance(SignedDuration::from_millis(1500));
        assert_eq!(limiter.check(&()).retry_after_secs, 899);
    }

    #[test]
    fn keys_are_independent() {
        let clock = clock();
        let limiter = per_ip(&clock);
        for _ in 0..5 {
            assert!(limiter.check(&ip("192.0.2.1")).allowed);
        }
        assert!(!limiter.check(&ip("192.0.2.1")).allowed);
        assert!(limiter.check(&ip("192.0.2.2")).allowed);
    }

    #[test]
    fn global_limiter_allows_60_per_hour() {
        let clock = clock();
        let limiter = FixedWindowLimiter::new(GLOBAL_LIMIT, GLOBAL_WINDOW, clock.clone());
        for _ in 0..60 {
            assert!(limiter.check(&()).allowed);
            clock.advance(SignedDuration::from_secs(30));
        }
        let denied = limiter.check(&());
        assert!(!denied.allowed);
        assert_eq!(denied.retry_after_secs, 3600 - 60 * 30);
        clock.advance(SignedDuration::from_secs(1800));
        assert!(limiter.check(&()).allowed);
    }

    #[test]
    fn key_cap_denies_new_keys_only() {
        let clock = clock();
        let limiter = per_ip(&clock);
        for i in 0..MAX_KEYS {
            let i = u32::try_from(i).unwrap();
            assert!(limiter.check(&IpAddr::from(i.to_be_bytes())).allowed);
        }
        assert_eq!(limiter.len(), MAX_KEYS);
        let overflow = IpAddr::from(u32::try_from(MAX_KEYS).unwrap().to_be_bytes());
        let denied = limiter.check(&overflow);
        assert!(!denied.allowed, "the 10 001st new key is denied");
        assert_eq!(denied.retry_after_secs, 900);
        // A known key still works.
        assert!(limiter.check(&IpAddr::from(0_u32.to_be_bytes())).allowed);

        // Once the windows are over (and a purge is due), new keys get in again.
        clock.advance(PER_IP_WINDOW);
        assert!(limiter.check(&overflow).allowed);
        assert_eq!(limiter.len(), 1);
    }

    #[test]
    fn purge_removes_expired_windows_at_most_once_per_minute() {
        let clock = clock();
        let limiter = per_ip(&clock);
        assert!(limiter.check(&ip("192.0.2.1")).allowed); // first check purges (nothing) at START
        clock.advance(SignedDuration::from_secs(30));
        assert!(limiter.check(&ip("192.0.2.2")).allowed);
        assert_eq!(limiter.len(), 2);

        // 192.0.2.1's window ends at START+900; at START+910 a purge is due and removes it.
        clock.advance(SignedDuration::from_secs(880));
        assert!(limiter.check(&ip("192.0.2.3")).allowed);
        assert_eq!(limiter.len(), 2, "expired 192.0.2.1 purged");

        // 192.0.2.2's window ends at START+930, but the last purge was 30 s ago: not purged yet.
        clock.advance(SignedDuration::from_secs(30));
        assert!(limiter.check(&ip("192.0.2.4")).allowed);
        assert_eq!(limiter.len(), 3);
        // A minute after the last purge it goes.
        clock.advance(SignedDuration::from_secs(30));
        assert!(limiter.check(&ip("192.0.2.4")).allowed);
        assert_eq!(limiter.len(), 2);
    }

    #[test]
    fn refund_returns_one_request() {
        let clock = clock();
        let limiter = FixedWindowLimiter::new(1, GLOBAL_WINDOW, clock.clone());
        assert!(limiter.check(&()).allowed);
        assert!(!limiter.check(&()).allowed);
        limiter.refund(&());
        assert!(limiter.check(&()).allowed);
        limiter.refund(&());
        limiter.refund(&()); // saturates
        assert!(limiter.check(&()).allowed);
        assert!(!limiter.check(&()).allowed);
    }

    #[test]
    fn zero_limit_denies_everything() {
        let clock = clock();
        let limiter = FixedWindowLimiter::new(0, GLOBAL_WINDOW, clock.clone());
        let denied = limiter.check(&());
        assert!(!denied.allowed);
        assert_eq!(denied.retry_after_secs, 3600);
    }

    #[test]
    fn rate_limits_check_global_first_and_refund_per_ip_denials() {
        let clock = clock();
        let dyn_clock: Arc<dyn Clock> = clock.clone();
        let limits = RateLimits::new(&dyn_clock);
        let one = Some(ip("192.0.2.1"));
        for _ in 0..5 {
            assert!(limits.check(one).allowed);
        }
        // 100 more from the same IP are denied per IP and do not use up the global budget.
        for _ in 0..100 {
            let denied = limits.check(one);
            assert!(!denied.allowed);
            assert_eq!(denied.retry_after_secs, 900);
        }
        // 55 more distinct IPs fill the global budget (5 + 55 = 60).
        for i in 0..55_u8 {
            assert!(limits.check(Some(IpAddr::from([198, 51, 100, i]))).allowed);
        }
        let denied = limits.check(Some(ip("203.0.113.9")));
        assert!(!denied.allowed);
        assert_eq!(denied.retry_after_secs, 3600);
        // Unknown client IP: only the global limit applies.
        assert!(!limits.check(None).allowed);
        clock.advance(GLOBAL_WINDOW);
        assert!(limits.check(None).allowed);
    }
}
