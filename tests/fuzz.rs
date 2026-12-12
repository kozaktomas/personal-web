//! Fuzz-style robustness tests (`docs/security-review.md` item 7): 10 000 random byte strings and 10 000 random
//! JSON values against `POST /api/v1/contact`, and 10 000 random strings plus mutated real tokens against the
//! captcha token verifier. Nothing may panic, the API answers only 4xx with a JSON body, nothing is delivered,
//! and no garbage token is accepted or fills the replay cache.
//!
//! The RNG is seeded, so a failure is reproducible; the seed is in the assertion message.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, header};
use common::{send, test_state};
use jiff::SignedDuration;
use kozak_in::clock::FixedClock;
use kozak_in::domain::captcha::Challenge;
use kozak_in::notify::CapturingNotifier;
use kozak_in::{AppState, build_app};
use rand::rngs::StdRng;
use rand::{RngExt, SeedableRng};
use serde_json::{Map, Value};

const SEED: u64 = 0x6b6f_7a61_6b2d_696e;
const ITERATIONS: usize = 10_000;
const URI: &str = "/api/v1/contact";
const FIELDS: [&str; 6] = [
    "name",
    "email",
    "content",
    "captcha_answer",
    "captcha_token",
    "website",
];

struct Harness {
    app: Router,
    state: AppState,
    clock: Arc<FixedClock>,
    notifier: Arc<CapturingNotifier>,
}

impl Harness {
    fn new() -> Self {
        let clock = Arc::new(FixedClock::new("2026-12-10T12:00:00Z".parse().unwrap()));
        let notifier = Arc::new(CapturingNotifier::new());
        let state = test_state()
            .with_clock(clock.clone())
            .with_notifier(notifier.clone());
        Self {
            app: build_app(state.clone()),
            state,
            clock,
            notifier,
        }
    }

    /// Posts `body` with `content_type`; returns the status. Moves the clock past both rate-limit windows first,
    /// so every request reaches the parser instead of the 429 branch.
    async fn post(&self, content_type: &str, body: Vec<u8>) -> (u16, Vec<u8>) {
        self.clock.advance(SignedDuration::from_hours(2));
        let request = Request::post(URI)
            .header(header::CONTENT_TYPE, content_type)
            .body(Body::from(body))
            .unwrap();
        let (response, body) = send(self.app.clone(), request).await;
        (response.status().as_u16(), body.to_vec())
    }
}

/// A random char: mostly ASCII (incl. control characters), sometimes any Unicode scalar value.
fn random_char(rng: &mut StdRng) -> char {
    if rng.random_bool(0.8) {
        char::from(rng.random_range(0_u8..=0x7f))
    } else {
        loop {
            if let Some(c) = char::from_u32(rng.random_range(0_u32..=0x10_ffff)) {
                return c;
            }
        }
    }
}

fn random_string(rng: &mut StdRng, max_len: usize) -> String {
    let len = rng.random_range(0..=max_len);
    (0..len).map(|_| random_char(rng)).collect()
}

/// A random JSON value of bounded depth.
fn random_json(rng: &mut StdRng, depth: u32) -> Value {
    let kinds = if depth == 0 { 4 } else { 6 };
    match rng.random_range(0..kinds) {
        0 => Value::Null,
        1 => Value::Bool(rng.random()),
        2 => match rng.random_range(0..3) {
            0 => Value::from(rng.random::<i64>()),
            1 => Value::from(rng.random::<u64>()),
            _ => Value::from(rng.random::<f64>() * 1e12),
        },
        3 => Value::String(random_string(rng, 300)),
        4 => Value::Array(
            (0..rng.random_range(0..5))
                .map(|_| random_json(rng, depth - 1))
                .collect(),
        ),
        _ => random_object(rng, depth - 1),
    }
}

/// An object whose keys are mostly the real field names, with values of random type.
fn random_object(rng: &mut StdRng, depth: u32) -> Value {
    let mut map = Map::new();
    for _ in 0..rng.random_range(0..8) {
        let key = if rng.random_bool(0.85) {
            FIELDS[rng.random_range(0..FIELDS.len())].to_owned()
        } else {
            random_string(rng, 12)
        };
        let value = if rng.random_bool(0.6) {
            Value::String(random_string(rng, 2_500))
        } else {
            random_json(rng, depth)
        };
        map.insert(key, value);
    }
    Value::Object(map)
}

#[track_caller]
fn assert_client_error(seed_note: &str, status: u16, body: &[u8]) {
    assert!(
        (400..500).contains(&status),
        "{seed_note}: status {status}, body {}",
        String::from_utf8_lossy(body)
    );
    assert!(
        serde_json::from_slice::<Value>(body).is_ok(),
        "{seed_note}: body is not JSON: {}",
        String::from_utf8_lossy(body)
    );
}

#[tokio::test]
async fn random_bytes_get_only_client_errors() {
    let h = Harness::new();
    let mut rng = StdRng::seed_from_u64(SEED);
    let content_types = [
        "application/json",
        "application/json; charset=utf-8",
        "text/plain",
        "application/x-www-form-urlencoded",
    ];
    for i in 0..ITERATIONS {
        let len = rng.random_range(0..=if i % 100 == 0 { 20_000 } else { 400 });
        let mut body = vec![0_u8; len];
        rng.fill(&mut body[..]);
        // Every 4th body starts like an object, so serde gets past the first byte.
        if i % 4 == 0 && !body.is_empty() {
            body[0] = b'{';
        }
        let content_type = content_types[i % content_types.len()];
        let (status, response) = h.post(content_type, body).await;
        assert_client_error(&format!("seed {SEED} iteration {i}"), status, &response);
    }
    assert!(h.notifier.messages().is_empty());
}

#[tokio::test]
async fn random_json_gets_only_client_errors() {
    let h = Harness::new();
    let mut rng = StdRng::seed_from_u64(SEED ^ 1);
    for i in 0..ITERATIONS {
        let value = if i % 2 == 0 {
            random_object(&mut rng, 3)
        } else {
            random_json(&mut rng, 4)
        };
        let (status, response) = h
            .post("application/json", serde_json::to_vec(&value).unwrap())
            .await;
        assert_client_error(
            &format!("seed {} iteration {i}", SEED ^ 1),
            status,
            &response,
        );
    }
    assert!(h.notifier.messages().is_empty());
}

#[test]
fn random_and_mutated_tokens_are_rejected_without_filling_the_replay_cache() {
    let h = Harness::new();
    let signer = &h.state.captcha;
    let mut rng = StdRng::seed_from_u64(SEED ^ 2);

    for i in 0..ITERATIONS {
        let token = match i % 3 {
            0 => random_string(&mut rng, 120),
            // Shaped like a token: v1.<43 chars>.<43 chars> from the base64url alphabet.
            1 => {
                const ALPHABET: &[u8] =
                    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
                let mut part = || -> String {
                    (0..43)
                        .map(|_| char::from(ALPHABET[rng.random_range(0..ALPHABET.len())]))
                        .collect()
                };
                format!("v1.{}.{}", part(), part())
            }
            _ => {
                let mut token = String::from("v1.");
                token.push_str(&random_string(&mut rng, 60));
                token.push('.');
                token.push_str(&random_string(&mut rng, 60));
                token
            }
        };
        assert!(
            signer.verify(&token).is_err(),
            "seed {} iteration {i}: {token:?} accepted",
            SEED ^ 2
        );
    }

    // Mutations of a genuine token: every changed string must fail; the genuine one still works afterwards,
    // because only a correctly signed token consumes its nonce.
    let challenge = Challenge {
        d3: 31,
        d0: 3,
        lower: 2,
        upper: 4,
    };
    let genuine = signer.issue(&challenge);
    h.clock.advance(SignedDuration::from_secs(10));
    for i in 0..ITERATIONS {
        let mut chars: Vec<char> = genuine.chars().collect();
        match rng.random_range(0..4) {
            0 => {
                let at = rng.random_range(0..chars.len());
                chars[at] = random_char(&mut rng);
            }
            1 => chars.truncate(rng.random_range(0..chars.len())),
            2 => chars.push(random_char(&mut rng)),
            _ => {
                let at = rng.random_range(0..chars.len());
                chars.insert(at, random_char(&mut rng));
            }
        }
        let mutated: String = chars.into_iter().collect();
        if mutated == genuine {
            continue;
        }
        assert!(
            signer.verify(&mutated).is_err(),
            "seed {} mutation {i}: {mutated:?} accepted",
            SEED ^ 2
        );
    }
    assert_eq!(signer.verify(&genuine), Ok(challenge));
    assert!(signer.verify(&genuine).is_err(), "replay accepted");
}
