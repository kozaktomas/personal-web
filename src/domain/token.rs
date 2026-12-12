//! Stateless, signed captcha tokens (design §8.4).
//!
//! The server never stores issued challenges: the challenge travels to the browser inside a token
//! `v1.<payload_b64url>.<mac_b64url>` whose 32-byte payload is
//!
//! ```text
//! d3:u16 | d0:u16 | lower:u16 | upper:u16 | issued_at_unix:u64 | nonce:[u8;16]    (big-endian)
//! ```
//!
//! and whose MAC is `HMAC-SHA256(secret, "kozak-in-captcha-v1" || payload)`. Unlike the original site, the client
//! cannot choose its own challenge. A token is valid from 3 s to 2 h after it was issued and only once: the
//! nonce goes into an in-memory [`ReplayCache`] on the first verification that passes the MAC and time checks.
//! The cache lives in the process, so a single replica is assumed.

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hmac::{Hmac, KeyInit, Mac};
use jiff::{SignedDuration, Timestamp};
use sha2::{Digest, Sha256};

use crate::clock::Clock;
use crate::domain::captcha::{self, Challenge};

/// How long a token stays valid after it was issued.
pub const TOKEN_TTL: SignedDuration = SignedDuration::from_hours(2);
/// Minimum age of a token before it is accepted (bots submit instantly).
pub const TOKEN_MIN_AGE: SignedDuration = SignedDuration::from_secs(3);
/// Maximum number of nonces in the replay cache; beyond it every new token is rejected as replayed.
pub const REPLAY_CACHE_CAP: usize = 50_000;
/// Minimum time between two purges of expired replay-cache entries.
pub const REPLAY_PURGE_INTERVAL: SignedDuration = SignedDuration::from_secs(60);

/// Version prefix of the token string.
const VERSION: &str = "v1";
/// Domain separation prefix of the MAC input.
const MAC_DOMAIN: &[u8] = b"kozak-in-captcha-v1";
/// Length of the decoded payload.
const PAYLOAD_LEN: usize = 32;
/// Length of an HMAC-SHA256 tag.
const MAC_LEN: usize = 32;
/// Length of the random nonce.
const NONCE_LEN: usize = 16;
/// Block size of SHA-256, i.e. the HMAC key size.
const SHA256_BLOCK_LEN: usize = 64;

type HmacSha256 = Hmac<Sha256>;

/// A token nonce.
pub type Nonce = [u8; NONCE_LEN];

/// Why a token was rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum TokenError {
    /// Not a `v1` token, bad base64, wrong lengths, or a correctly signed challenge that is not in the table.
    #[error("malformed captcha token")]
    Malformed,
    /// The MAC does not match (tampered with, or signed with another secret).
    #[error("bad captcha token signature")]
    BadSignature,
    /// Older than [`TOKEN_TTL`].
    #[error("captcha token expired")]
    Expired,
    /// Younger than [`TOKEN_MIN_AGE`] (or issued in the future).
    #[error("captcha token too fresh")]
    TooFresh,
    /// Already verified once, or the replay cache is full.
    #[error("captcha token already used")]
    Replayed,
}

/// The decoded fields of a payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Payload {
    challenge: Challenge,
    issued_at: u64,
    nonce: Nonce,
}

impl Payload {
    fn encode(&self) -> [u8; PAYLOAD_LEN] {
        let mut out = [0_u8; PAYLOAD_LEN];
        let c = &self.challenge;
        out[0..2].copy_from_slice(&c.d3.to_be_bytes());
        out[2..4].copy_from_slice(&c.d0.to_be_bytes());
        out[4..6].copy_from_slice(&c.lower.to_be_bytes());
        out[6..8].copy_from_slice(&c.upper.to_be_bytes());
        out[8..16].copy_from_slice(&self.issued_at.to_be_bytes());
        out[16..32].copy_from_slice(&self.nonce);
        out
    }

    fn decode(bytes: &[u8; PAYLOAD_LEN]) -> Self {
        let u16_at = |i: usize| u16::from_be_bytes([bytes[i], bytes[i + 1]]);
        let mut issued_at = [0_u8; 8];
        issued_at.copy_from_slice(&bytes[8..16]);
        let mut nonce = [0_u8; NONCE_LEN];
        nonce.copy_from_slice(&bytes[16..32]);
        Self {
            challenge: Challenge {
                d3: u16_at(0),
                d0: u16_at(2),
                lower: u16_at(4),
                upper: u16_at(6),
            },
            issued_at: u64::from_be_bytes(issued_at),
            nonce,
        }
    }
}

/// Issues and verifies captcha tokens. Holds the keyed HMAC state (not the raw secret) and the replay cache.
pub struct CaptchaSigner {
    mac: HmacSha256,
    clock: Arc<dyn Clock>,
    replay: ReplayCache,
}

impl CaptchaSigner {
    /// A signer keyed with `secret` (any length; config enforces ≥ 32 bytes) that reads time from `clock`.
    #[must_use]
    pub fn new(secret: &[u8], clock: Arc<dyn Clock>) -> Self {
        Self::with_replay_cache(secret, Arc::clone(&clock), ReplayCache::new(clock))
    }

    fn with_replay_cache(secret: &[u8], clock: Arc<dyn Clock>, replay: ReplayCache) -> Self {
        Self {
            mac: HmacSha256::new(&hmac_key(secret).into()),
            clock,
            replay,
        }
    }

    /// Issues a token for `challenge`, stamped with the current time and a fresh random nonce.
    #[must_use]
    pub fn issue(&self, challenge: &Challenge) -> String {
        let mut nonce = [0_u8; NONCE_LEN];
        rand::fill(&mut nonce[..]);
        let issued_at = u64::try_from(self.clock.now().as_second()).unwrap_or(0);
        self.encode(&Payload {
            challenge: *challenge,
            issued_at,
            nonce,
        })
    }

    /// Checks `token` and returns its challenge.
    ///
    /// Order: format → MAC (constant time) → challenge in the table → age → replay cache. Only a token that passes
    /// everything before the replay check consumes its nonce, so garbage cannot fill the cache and a too-fresh
    /// token can be retried.
    ///
    /// # Errors
    /// The first [`TokenError`] that applies.
    pub fn verify(&self, token: &str) -> Result<Challenge, TokenError> {
        let mut parts = token.split('.');
        let (Some(version), Some(payload_b64), Some(mac_b64), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return Err(TokenError::Malformed);
        };
        if version != VERSION {
            return Err(TokenError::Malformed);
        }
        let payload_bytes: [u8; PAYLOAD_LEN] = decode_fixed(payload_b64)?;
        let tag: [u8; MAC_LEN] = decode_fixed(mac_b64)?;

        self.keyed(&payload_bytes)
            .verify_slice(&tag)
            .map_err(|_| TokenError::BadSignature)?;

        let payload = Payload::decode(&payload_bytes);
        // Defence in depth: only we can sign, and we only sign table entries.
        if !captcha::is_known(&payload.challenge) {
            return Err(TokenError::Malformed);
        }

        let issued_at = i64::try_from(payload.issued_at)
            .ok()
            .and_then(|secs| Timestamp::from_second(secs).ok())
            .ok_or(TokenError::Malformed)?;
        let age = self.clock.now().duration_since(issued_at);
        if age < TOKEN_MIN_AGE {
            return Err(TokenError::TooFresh);
        }
        if age > TOKEN_TTL {
            return Err(TokenError::Expired);
        }

        let expires_at = issued_at.saturating_add(TOKEN_TTL).unwrap_or(issued_at);
        if !self.replay.check_and_insert(payload.nonce, expires_at) {
            return Err(TokenError::Replayed);
        }
        Ok(payload.challenge)
    }

    fn encode(&self, payload: &Payload) -> String {
        let bytes = payload.encode();
        let tag = self.keyed(&bytes).finalize().into_bytes();
        format!(
            "{VERSION}.{}.{}",
            URL_SAFE_NO_PAD.encode(bytes),
            URL_SAFE_NO_PAD.encode(tag)
        )
    }

    /// The HMAC state after absorbing `domain || payload`.
    fn keyed(&self, payload: &[u8]) -> HmacSha256 {
        let mut mac = self.mac.clone();
        mac.update(MAC_DOMAIN);
        mac.update(payload);
        mac
    }
}

impl fmt::Debug for CaptchaSigner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CaptchaSigner")
            .field("key", &"[redacted]")
            .field("replay_cache_len", &self.replay.len())
            .finish_non_exhaustive()
    }
}

/// The HMAC-SHA256 key block for `secret` as RFC 2104 derives it: keys longer than the block are hashed first,
/// then zero-padded to 64 bytes. Lets [`CaptchaSigner::new`] use the infallible `KeyInit::new` (a test checks it
/// against `new_from_slice`).
fn hmac_key(secret: &[u8]) -> [u8; SHA256_BLOCK_LEN] {
    let mut key = [0_u8; SHA256_BLOCK_LEN];
    if secret.len() > SHA256_BLOCK_LEN {
        key[..32].copy_from_slice(&Sha256::digest(secret));
    } else {
        key[..secret.len()].copy_from_slice(secret);
    }
    key
}

/// Decodes canonical unpadded base64url into exactly `N` bytes.
fn decode_fixed<const N: usize>(input: &str) -> Result<[u8; N], TokenError> {
    // Reject oversized input before allocating.
    if input.len() > N.div_ceil(3) * 4 {
        return Err(TokenError::Malformed);
    }
    let bytes = URL_SAFE_NO_PAD
        .decode(input)
        .map_err(|_| TokenError::Malformed)?;
    bytes.try_into().map_err(|_| TokenError::Malformed)
}

/// In-memory set of used nonces with the instant their token expires.
///
/// Expired entries are purged on insert, at most once per [`REPLAY_PURGE_INTERVAL`]. When the cache holds
/// [`REPLAY_CACHE_CAP`] entries, new nonces are rejected (fail closed) until a purge frees space.
pub struct ReplayCache {
    inner: Mutex<ReplayInner>,
    clock: Arc<dyn Clock>,
    cap: usize,
}

struct ReplayInner {
    entries: HashMap<Nonce, Timestamp>,
    last_purge: Option<Timestamp>,
}

impl ReplayCache {
    /// An empty cache with the default capacity [`REPLAY_CACHE_CAP`].
    #[must_use]
    pub fn new(clock: Arc<dyn Clock>) -> Self {
        Self::with_cap(clock, REPLAY_CACHE_CAP)
    }

    /// An empty cache holding at most `cap` entries.
    #[must_use]
    pub fn with_cap(clock: Arc<dyn Clock>, cap: usize) -> Self {
        Self {
            inner: Mutex::new(ReplayInner {
                entries: HashMap::new(),
                last_purge: None,
            }),
            clock,
            cap,
        }
    }

    /// Records `nonce` (valid until `expires_at`). Returns `true` when it was not seen before and there was room,
    /// `false` when it is a replay or the cache is full.
    pub fn check_and_insert(&self, nonce: Nonce, expires_at: Timestamp) -> bool {
        let now = self.clock.now();
        let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        if inner.entries.contains_key(&nonce) {
            return false;
        }
        let purge_due = inner
            .last_purge
            .is_none_or(|last| now.duration_since(last) > REPLAY_PURGE_INTERVAL);
        if purge_due {
            inner.entries.retain(|_, expiry| *expiry > now);
            inner.last_purge = Some(now);
        }
        if inner.entries.len() >= self.cap {
            return false;
        }
        inner.entries.insert(nonce, expires_at);
        true
    }

    /// Number of stored nonces.
    #[must_use]
    pub fn len(&self) -> usize {
        self.inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entries
            .len()
    }

    /// `true` when no nonce is stored.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl fmt::Debug for ReplayCache {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ReplayCache")
            .field("len", &self.len())
            .field("cap", &self.cap)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use crate::clock::FixedClock;
    use crate::domain::captcha::random_challenge;

    const SECRET: &[u8] = b"test-secret-0123456789abcdefghijklmnop";
    const START: &str = "2026-12-12T10:00:00Z";

    fn clock() -> Arc<FixedClock> {
        Arc::new(FixedClock::new(START.parse().unwrap()))
    }

    fn signer(clock: &Arc<FixedClock>) -> CaptchaSigner {
        CaptchaSigner::new(SECRET, Arc::clone(clock) as Arc<dyn Clock>)
    }

    fn challenge() -> Challenge {
        Challenge {
            d3: 31,
            d0: 3,
            lower: 2,
            upper: 4,
        }
    }

    fn secs(s: i64) -> SignedDuration {
        SignedDuration::from_secs(s)
    }

    /// Replaces the part `index` (0 = version, 1 = payload, 2 = mac) of `token`.
    fn with_part(token: &str, index: usize, part: &str) -> String {
        let mut parts: Vec<&str> = token.split('.').collect();
        parts[index] = part;
        parts.join(".")
    }

    /// Flips one bit of the decoded part `index` and re-encodes it.
    fn flip(token: &str, index: usize, byte: usize) -> String {
        let part = token.split('.').nth(index).unwrap();
        let mut bytes = URL_SAFE_NO_PAD.decode(part).unwrap();
        bytes[byte] ^= 0x01;
        with_part(token, index, &URL_SAFE_NO_PAD.encode(bytes))
    }

    #[test]
    fn token_has_the_documented_format() {
        let clock = clock();
        let signer = signer(&clock);
        let token = signer.issue(&challenge());
        let parts: Vec<&str> = token.split('.').collect();
        assert_eq!(parts.len(), 3);
        assert_eq!(parts[0], "v1");

        let payload = URL_SAFE_NO_PAD.decode(parts[1]).unwrap();
        assert_eq!(payload.len(), 32);
        assert_eq!(&payload[0..8], &[0, 31, 0, 3, 0, 2, 0, 4]);
        let issued: Timestamp = START.parse().unwrap();
        assert_eq!(
            payload[8..16],
            u64::try_from(issued.as_second()).unwrap().to_be_bytes()
        );

        // MAC = HMAC-SHA256(secret, domain || payload), computed independently.
        let mut mac = HmacSha256::new_from_slice(SECRET).unwrap();
        mac.update(b"kozak-in-captcha-v1");
        mac.update(&payload);
        let expected = mac.finalize().into_bytes();
        assert_eq!(URL_SAFE_NO_PAD.decode(parts[2]).unwrap(), expected.to_vec());
    }

    #[test]
    fn nonces_are_random() {
        let clock = clock();
        let signer = signer(&clock);
        let a = signer.issue(&challenge());
        let b = signer.issue(&challenge());
        assert_ne!(a, b);
    }

    #[test]
    fn round_trip_after_ten_seconds() {
        let clock = clock();
        let signer = signer(&clock);
        let token = signer.issue(&challenge());
        clock.advance(secs(10));
        assert_eq!(signer.verify(&token), Ok(challenge()));
    }

    #[test]
    fn too_fresh_then_valid() {
        let clock = clock();
        let signer = signer(&clock);
        let token = signer.issue(&challenge());
        assert_eq!(signer.verify(&token), Err(TokenError::TooFresh));
        clock.advance(secs(1));
        assert_eq!(signer.verify(&token), Err(TokenError::TooFresh));
        // A too-fresh attempt does not consume the nonce.
        clock.advance(secs(2));
        assert_eq!(signer.verify(&token), Ok(challenge()));
    }

    #[test]
    fn issued_in_the_future_is_too_fresh() {
        let clock = clock();
        let signer = signer(&clock);
        let token = signer.issue(&challenge());
        clock.advance(secs(-60));
        assert_eq!(signer.verify(&token), Err(TokenError::TooFresh));
    }

    #[test]
    fn expires_after_two_hours() {
        let clock = clock();
        let signer = signer(&clock);
        let token = signer.issue(&challenge());
        clock.advance(secs(2 * 3600 + 1));
        assert_eq!(signer.verify(&token), Err(TokenError::Expired));

        let token = signer.issue(&challenge());
        clock.advance(secs(2 * 3600));
        assert_eq!(signer.verify(&token), Ok(challenge()));
    }

    #[test]
    fn second_verify_is_replayed() {
        let clock = clock();
        let signer = signer(&clock);
        let token = signer.issue(&challenge());
        clock.advance(secs(10));
        assert_eq!(signer.verify(&token), Ok(challenge()));
        assert_eq!(signer.verify(&token), Err(TokenError::Replayed));
        clock.advance(secs(600));
        assert_eq!(signer.verify(&token), Err(TokenError::Replayed));
    }

    #[test]
    fn tampering_is_a_bad_signature() {
        let clock = clock();
        let signer = signer(&clock);
        let token = signer.issue(&challenge());
        clock.advance(secs(10));
        for byte in [0, 1, 7, 8, 15, 16, 31] {
            assert_eq!(
                signer.verify(&flip(&token, 1, byte)),
                Err(TokenError::BadSignature),
                "payload byte {byte}"
            );
        }
        for byte in [0, 15, 31] {
            assert_eq!(
                signer.verify(&flip(&token, 2, byte)),
                Err(TokenError::BadSignature),
                "mac byte {byte}"
            );
        }
        // Rejected attempts did not consume the nonce.
        assert_eq!(signer.verify(&token), Ok(challenge()));
    }

    #[test]
    fn another_secret_is_a_bad_signature() {
        let clock = clock();
        let other = CaptchaSigner::new(
            b"test-secret-another-one-0123456789abcdef",
            Arc::clone(&clock) as Arc<dyn Clock>,
        );
        let token = other.issue(&challenge());
        clock.advance(secs(10));
        assert_eq!(signer(&clock).verify(&token), Err(TokenError::BadSignature));
    }

    #[test]
    fn malformed_tokens() {
        let clock = clock();
        let signer = signer(&clock);
        let token = signer.issue(&challenge());
        clock.advance(secs(10));
        let (payload, mac) = {
            let parts: Vec<&str> = token.split('.').collect();
            (parts[1].to_owned(), parts[2].to_owned())
        };
        let short = URL_SAFE_NO_PAD.encode([0_u8; 31]);
        let long = URL_SAFE_NO_PAD.encode([0_u8; 33]);
        let cases = [
            String::new(),
            "v1".to_owned(),
            with_part(&token, 0, "v2"),
            with_part(&token, 0, "V1"),
            format!("v1.{payload}"),
            format!("v1.{payload}."),
            format!("v1..{mac}"),
            format!("{token}.extra"),
            format!("v1.{payload}.{mac}="),
            with_part(&token, 1, "not base64!"),
            with_part(&token, 1, &format!("{payload}=")),
            with_part(&token, 1, &format!("+{}", &payload[1..])),
            with_part(&token, 2, &format!("/{}", &mac[1..])),
            with_part(&token, 1, &short),
            with_part(&token, 1, &long),
            with_part(&token, 2, &short),
            with_part(&token, 2, &long),
            with_part(&token, 1, &"A".repeat(10_000)),
        ];
        for case in &cases {
            assert_eq!(signer.verify(case), Err(TokenError::Malformed), "{case:?}");
        }
        // Still unused.
        assert_eq!(signer.verify(&token), Ok(challenge()));
    }

    #[test]
    fn signed_challenge_outside_the_table_is_malformed() {
        let clock = clock();
        let signer = signer(&clock);
        let issued_at = u64::try_from(clock.now().as_second()).unwrap();
        for challenge in [
            Challenge {
                d3: 65,
                d0: 2,
                lower: 2,
                upper: 4,
            },
            Challenge {
                d3: 2,
                d0: 2,
                lower: 0,
                upper: 4,
            },
        ] {
            let token = signer.encode(&Payload {
                challenge,
                issued_at,
                nonce: [7; 16],
            });
            assert_eq!(signer.verify(&token), Err(TokenError::Malformed));
        }
        clock.advance(secs(10));
        let token = signer.encode(&Payload {
            challenge: Challenge {
                d3: 1,
                d0: 1,
                lower: 1,
                upper: 1,
            },
            issued_at,
            nonce: [8; 16],
        });
        assert_eq!(signer.verify(&token), Err(TokenError::Malformed));
        assert!(signer.replay.is_empty());
    }

    #[test]
    fn issued_at_beyond_the_timestamp_range_is_malformed() {
        let clock = clock();
        let signer = signer(&clock);
        let token = signer.encode(&Payload {
            challenge: challenge(),
            issued_at: u64::MAX,
            nonce: [9; 16],
        });
        assert_eq!(signer.verify(&token), Err(TokenError::Malformed));
    }

    #[test]
    fn garbage_does_not_fill_the_replay_cache() {
        let clock = clock();
        let signer = signer(&clock);
        let token = signer.issue(&challenge());
        let _ = signer.verify(&flip(&token, 1, 20));
        let _ = signer.verify(&token); // too fresh
        assert!(signer.replay.is_empty());
        clock.advance(secs(2 * 3600 + 1));
        let _ = signer.verify(&token); // expired
        assert!(signer.replay.is_empty());
    }

    #[test]
    fn thousand_random_tokens_verify_once() {
        let clock = clock();
        let signer = signer(&clock);
        let mut rng = rand::rng();
        let issued: Vec<(Challenge, String)> = (0..1_000)
            .map(|_| {
                let c = random_challenge(&mut rng);
                (c, signer.issue(&c))
            })
            .collect();
        clock.advance(secs(10));
        for (c, token) in &issued {
            assert_eq!(signer.verify(token), Ok(*c));
        }
        for (_, token) in &issued {
            assert_eq!(signer.verify(token), Err(TokenError::Replayed));
        }
        assert_eq!(signer.replay.len(), 1_000);
    }

    #[test]
    fn full_replay_cache_rejects_valid_tokens() {
        let clock = clock();
        let dyn_clock: Arc<dyn Clock> = Arc::clone(&clock) as Arc<dyn Clock>;
        let signer = CaptchaSigner::with_replay_cache(
            SECRET,
            Arc::clone(&dyn_clock),
            ReplayCache::with_cap(dyn_clock, 2),
        );
        let tokens: Vec<String> = (0..3).map(|_| signer.issue(&challenge())).collect();
        clock.advance(secs(10));
        assert_eq!(signer.verify(&tokens[0]), Ok(challenge()));
        assert_eq!(signer.verify(&tokens[1]), Ok(challenge()));
        assert_eq!(signer.verify(&tokens[2]), Err(TokenError::Replayed));
    }

    #[test]
    fn hmac_key_matches_new_from_slice() {
        for secret in [
            &b""[..],
            b"short",
            SECRET,
            &[0x5a; 64],
            &[0xa5; 65],
            &[1; 200],
        ] {
            let mut ours = HmacSha256::new(&hmac_key(secret).into());
            let mut reference = HmacSha256::new_from_slice(secret).unwrap();
            ours.update(b"message");
            reference.update(b"message");
            assert_eq!(
                ours.finalize().into_bytes(),
                reference.finalize().into_bytes(),
                "key length {}",
                secret.len()
            );
        }
    }

    #[test]
    fn debug_does_not_leak_the_key() {
        let clock = clock();
        let out = format!("{:?}", signer(&clock));
        assert!(out.contains("[redacted]"));
        assert!(!out.contains("test-secret"));
    }

    // ReplayCache

    fn cache(clock: &Arc<FixedClock>, cap: usize) -> ReplayCache {
        ReplayCache::with_cap(Arc::clone(clock) as Arc<dyn Clock>, cap)
    }

    #[test]
    fn replay_cache_rejects_a_known_nonce() {
        let clock = clock();
        let cache = cache(&clock, 10);
        let expires = clock.now() + secs(3600);
        assert!(cache.check_and_insert([1; 16], expires));
        assert!(!cache.check_and_insert([1; 16], expires));
        assert!(cache.check_and_insert([2; 16], expires));
        assert_eq!(cache.len(), 2);
    }

    #[test]
    fn replay_cache_purges_expired_entries_at_most_once_a_minute() {
        let clock = clock();
        let cache = cache(&clock, 10);
        let now = clock.now();
        assert!(cache.check_and_insert([1; 16], now + secs(10)));
        assert!(cache.check_and_insert([2; 16], now + secs(3600)));

        // [1] expired, but the last purge (on the first insert) is not older than 60 s yet.
        clock.advance(secs(30));
        assert!(cache.check_and_insert([3; 16], now + secs(3600)));
        assert_eq!(cache.len(), 3);

        // > 60 s since the last purge: [1] goes away, [2] and [3] stay.
        clock.advance(secs(31));
        assert!(cache.check_and_insert([4; 16], now + secs(3600)));
        assert_eq!(cache.len(), 3);
        assert!(!cache.check_and_insert([2; 16], now + secs(3600)));
        assert!(!cache.check_and_insert([3; 16], now + secs(3600)));
        assert!(cache.check_and_insert([1; 16], now + secs(3600)));
    }

    #[test]
    fn replay_cache_cap_rejects_until_a_purge_frees_space() {
        let clock = clock();
        let cache = cache(&clock, 3);
        let now = clock.now();
        assert!(cache.check_and_insert([1; 16], now + secs(10)));
        assert!(cache.check_and_insert([2; 16], now + secs(3600)));
        assert!(cache.check_and_insert([3; 16], now + secs(3600)));
        assert!(!cache.check_and_insert([4; 16], now + secs(3600)));
        assert_eq!(cache.len(), 3);

        clock.advance(secs(61));
        assert!(cache.check_and_insert([4; 16], now + secs(3600)));
        assert!(!cache.check_and_insert([5; 16], now + secs(3600)));
    }

    #[test]
    fn replay_cache_default_cap_is_50_000() {
        let clock = clock();
        let cache = ReplayCache::new(Arc::clone(&clock) as Arc<dyn Clock>);
        let expires = clock.now() + secs(3600);
        for i in 0..50_000_u32 {
            let mut nonce = [0_u8; 16];
            nonce[..4].copy_from_slice(&i.to_be_bytes());
            assert!(cache.check_and_insert(nonce, expires));
        }
        assert!(!cache.check_and_insert([0xff; 16], expires));
        assert_eq!(cache.len(), 50_000);
    }
}
