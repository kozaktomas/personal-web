//! The client IP of a request (design §8.3) and its rate-limit key.
//!
//! The IP comes from `TRUSTED_CLIENT_IP_HEADER` (e.g. `CF-Connecting-IP` behind the Cloudflare tunnel) when that
//! is configured and its value parses as an IP; otherwise from the TCP peer address (`ConnectInfo`, which the
//! server provides through `into_make_service_with_connect_info`). A header that is not configured is ignored,
//! so a client cannot spoof its IP; `X-Forwarded-For` is never trusted implicitly.

use std::net::{IpAddr, Ipv6Addr, SocketAddr};

use axum::http::HeaderMap;

use crate::config::Config;

/// Number of leading bits of an IPv6 address that form the rate-limit key (one /64 is one subscriber).
pub const IPV6_KEY_PREFIX_BITS: u32 = 64;

/// The client IP: the first entry of the trusted header when configured and valid, else the peer address
/// (`None` when neither is available, e.g. a test request without connect info).
///
/// IPv4-mapped IPv6 addresses (`::ffff:192.0.2.1`, seen on a dual-stack listener) are returned as IPv4.
#[must_use]
pub fn client_ip(headers: &HeaderMap, peer: Option<SocketAddr>, config: &Config) -> Option<IpAddr> {
    config
        .trusted_client_ip_header
        .as_deref()
        .and_then(|name| headers.get(name))
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(',').next())
        .and_then(|first| first.trim().parse::<IpAddr>().ok())
        .or_else(|| peer.map(|addr| addr.ip()))
        .map(|ip| ip.to_canonical())
}

/// The key the per-IP rate limiter counts under: an IPv4 address as is, an IPv6 address reduced to its /64
/// prefix (a single host usually controls a whole /64, so per-address keys would be trivial to evade).
#[must_use]
pub fn rate_limit_key(ip: IpAddr) -> IpAddr {
    match ip.to_canonical() {
        IpAddr::V4(v4) => IpAddr::V4(v4),
        IpAddr::V6(v6) => {
            let mask = u128::MAX << (128 - IPV6_KEY_PREFIX_BITS);
            IpAddr::V6(Ipv6Addr::from(v6.to_bits() & mask))
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::collections::HashMap;

    use axum::http::HeaderValue;

    use super::*;

    fn config(header: Option<&str>) -> Config {
        let mut map: HashMap<String, String> = HashMap::from([
            (
                "CAPTCHA_SECRET".to_owned(),
                "test-secret-0123456789abcdefghijklmnop".to_owned(),
            ),
            (
                "DISCORD_WEBHOOK_URL".to_owned(),
                "https://discord.invalid/api/webhooks/1/test-token".to_owned(),
            ),
        ]);
        if let Some(header) = header {
            map.insert("TRUSTED_CLIENT_IP_HEADER".to_owned(), header.to_owned());
        }
        Config::from_map(&map).unwrap()
    }

    fn headers(value: &str) -> HeaderMap {
        let mut map = HeaderMap::new();
        map.insert("cf-connecting-ip", HeaderValue::from_str(value).unwrap());
        map
    }

    fn peer() -> Option<SocketAddr> {
        Some("192.0.2.1:5555".parse().unwrap())
    }

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn configured_valid_header_wins() {
        let trusted = config(Some("CF-Connecting-IP"));
        assert_eq!(
            client_ip(&headers("198.51.100.7"), peer(), &trusted),
            Some(ip("198.51.100.7"))
        );
        assert_eq!(
            client_ip(&headers(" 2001:db8::1 "), peer(), &trusted),
            Some(ip("2001:db8::1"))
        );
    }

    #[test]
    fn comma_list_takes_the_first_entry() {
        let trusted = config(Some("CF-Connecting-IP"));
        assert_eq!(
            client_ip(&headers("1.2.3.4, 10.0.0.1"), peer(), &trusted),
            Some(ip("1.2.3.4"))
        );
        // An invalid first entry is not skipped in favour of a later one.
        assert_eq!(
            client_ip(&headers("bogus, 10.0.0.1"), peer(), &trusted),
            Some(ip("192.0.2.1"))
        );
    }

    #[test]
    fn garbage_falls_back_to_the_peer() {
        let trusted = config(Some("CF-Connecting-IP"));
        for garbage in ["not-an-ip", "", "1.2.3.4:80", "1.2.3", "[2001:db8::1]"] {
            assert_eq!(
                client_ip(&headers(garbage), peer(), &trusted),
                Some(ip("192.0.2.1")),
                "{garbage:?}"
            );
        }
        let mut non_ascii = HeaderMap::new();
        non_ascii.insert(
            "cf-connecting-ip",
            HeaderValue::from_bytes(b"1.2.3.4\xff").unwrap(),
        );
        assert_eq!(
            client_ip(&non_ascii, peer(), &trusted),
            Some(ip("192.0.2.1"))
        );
        assert_eq!(
            client_ip(&HeaderMap::new(), peer(), &trusted),
            Some(ip("192.0.2.1"))
        );
        assert_eq!(client_ip(&HeaderMap::new(), None, &trusted), None);
    }

    #[test]
    fn unconfigured_header_is_ignored() {
        let plain = config(None);
        assert_eq!(
            client_ip(&headers("198.51.100.7"), peer(), &plain),
            Some(ip("192.0.2.1")),
            "spoofing ignored"
        );
        let mut xff = HeaderMap::new();
        xff.insert("x-forwarded-for", HeaderValue::from_static("198.51.100.7"));
        assert_eq!(client_ip(&xff, peer(), &plain), Some(ip("192.0.2.1")));
        assert_eq!(client_ip(&HeaderMap::new(), None, &plain), None);
    }

    #[test]
    fn mapped_ipv4_is_canonicalized() {
        let plain = config(None);
        let mapped: SocketAddr = "[::ffff:192.0.2.9]:80".parse().unwrap();
        assert_eq!(
            client_ip(&HeaderMap::new(), Some(mapped), &plain),
            Some(ip("192.0.2.9"))
        );
    }

    #[test]
    fn ipv6_key_is_the_64_prefix() {
        assert_eq!(
            rate_limit_key(ip("2001:db8:1:2:3:4:5:6")),
            ip("2001:db8:1:2::")
        );
        assert_eq!(
            rate_limit_key(ip("2001:db8:1:2:ffff:ffff:ffff:ffff")),
            rate_limit_key(ip("2001:db8:1:2::1"))
        );
        assert_ne!(
            rate_limit_key(ip("2001:db8:1:2::1")),
            rate_limit_key(ip("2001:db8:1:3::1"))
        );
        assert_eq!(rate_limit_key(ip("192.0.2.1")), ip("192.0.2.1"));
        assert_eq!(rate_limit_key(ip("::ffff:192.0.2.1")), ip("192.0.2.1"));
    }
}
