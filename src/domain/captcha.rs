//! The integral captcha (design §8.4, facts.md §Captcha): the same 99 challenges as the original site and an exact
//! integer solver.
//!
//! A challenge is the definite integral ∫ from `lower` to `upper` of (`d3`·x³ + `d0`) dx. Every table entry has an
//! integer result, so visitors can type a whole number.

use std::sync::LazyLock;

use rand::{Rng, RngExt};

/// One captcha challenge: ∫ from `lower` to `upper` of (`d3`·x³ + `d0`) dx.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Challenge {
    /// Coefficient of x³.
    pub d3: u16,
    /// Constant term.
    pub d0: u16,
    /// Lower integration limit.
    pub lower: u16,
    /// Upper integration limit.
    pub upper: u16,
}

/// Lower integration limit of every table entry.
const LOWER: u16 = 2;
/// Upper integration limit of every table entry.
const UPPER: u16 = 4;

/// `(d0, inclusive range of d3)` groups, in the order of the original site's table (facts.md §Captcha).
const GROUPS: [(u16, u16, u16); 3] = [(2, 2, 64), (3, 2, 34), (4, 2, 4)];

/// The 99 challenges of the original site, in its order.
static TABLE: LazyLock<Vec<Challenge>> = LazyLock::new(|| {
    GROUPS
        .iter()
        .flat_map(|&(d0, from, to)| {
            (from..=to).map(move |d3| Challenge {
                d3,
                d0,
                lower: LOWER,
                upper: UPPER,
            })
        })
        .collect()
});

/// All challenges a token may carry (the original table, 99 entries).
#[must_use]
pub fn table() -> &'static [Challenge] {
    &TABLE
}

/// `true` when `challenge` is one of the table entries.
#[must_use]
pub fn is_known(challenge: &Challenge) -> bool {
    TABLE.contains(challenge)
}

/// A uniformly random table entry.
pub fn random_challenge<R: Rng + ?Sized>(rng: &mut R) -> Challenge {
    let table = table();
    let index = rng.random_range(0..table.len());
    table.get(index).copied().unwrap_or(Challenge {
        d3: 2,
        d0: 2,
        lower: LOWER,
        upper: UPPER,
    })
}

/// The exact value of the integral: `d3 * (upper⁴ - lower⁴) / 4 + d0 * (upper - lower)`.
///
/// Computed with integers only. The result is exact for every table entry (the division by 4 has no remainder;
/// a test checks all of them). For arbitrary input the division truncates towards zero and the result saturates
/// at the limits of `i64` (the intermediate value is computed in `i128`, so it never overflows).
#[must_use]
pub fn solve(challenge: &Challenge) -> i64 {
    let d3 = i128::from(challenge.d3);
    let d0 = i128::from(challenge.d0);
    let lower = i128::from(challenge.lower);
    let upper = i128::from(challenge.upper);
    let value = d3 * (upper.pow(4) - lower.pow(4)) / 4 + d0 * (upper - lower);
    i64::try_from(value).unwrap_or(if value < 0 { i64::MIN } else { i64::MAX })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::collections::HashSet;

    use super::*;

    /// `(d0, d3)` of every row of the original site's challenge table (rows `[d0, d3, upper, lower]`, git history at
    /// 29c0a25), in its order.
    const ORIGINAL_TABLE: [(u16, u16); 99] = [
        (2, 2),
        (2, 3),
        (2, 4),
        (2, 5),
        (2, 6),
        (2, 7),
        (2, 8),
        (2, 9),
        (2, 10),
        (2, 11),
        (2, 12),
        (2, 13),
        (2, 14),
        (2, 15),
        (2, 16),
        (2, 17),
        (2, 18),
        (2, 19),
        (2, 20),
        (2, 21),
        (2, 22),
        (2, 23),
        (2, 24),
        (2, 25),
        (2, 26),
        (2, 27),
        (2, 28),
        (2, 29),
        (2, 30),
        (2, 31),
        (2, 32),
        (2, 33),
        (2, 34),
        (2, 35),
        (2, 36),
        (2, 37),
        (2, 38),
        (2, 39),
        (2, 40),
        (2, 41),
        (2, 42),
        (2, 43),
        (2, 44),
        (2, 45),
        (2, 46),
        (2, 47),
        (2, 48),
        (2, 49),
        (2, 50),
        (2, 51),
        (2, 52),
        (2, 53),
        (2, 54),
        (2, 55),
        (2, 56),
        (2, 57),
        (2, 58),
        (2, 59),
        (2, 60),
        (2, 61),
        (2, 62),
        (2, 63),
        (2, 64),
        (3, 2),
        (3, 3),
        (3, 4),
        (3, 5),
        (3, 6),
        (3, 7),
        (3, 8),
        (3, 9),
        (3, 10),
        (3, 11),
        (3, 12),
        (3, 13),
        (3, 14),
        (3, 15),
        (3, 16),
        (3, 17),
        (3, 18),
        (3, 19),
        (3, 20),
        (3, 21),
        (3, 22),
        (3, 23),
        (3, 24),
        (3, 25),
        (3, 26),
        (3, 27),
        (3, 28),
        (3, 29),
        (3, 30),
        (3, 31),
        (3, 32),
        (3, 33),
        (3, 34),
        (4, 2),
        (4, 3),
        (4, 4),
    ];

    fn challenge(d3: u16, d0: u16) -> Challenge {
        Challenge {
            d3,
            d0,
            lower: 2,
            upper: 4,
        }
    }

    #[test]
    fn table_equals_the_original_table() {
        let expected: Vec<Challenge> = ORIGINAL_TABLE
            .iter()
            .map(|&(d0, d3)| challenge(d3, d0))
            .collect();
        assert_eq!(table(), expected.as_slice());
    }

    #[test]
    fn table_has_99_distinct_entries_on_2_to_4() {
        assert_eq!(table().len(), 99);
        assert!(table().iter().all(|c| c.lower == 2 && c.upper == 4));
        let distinct: HashSet<_> = table().iter().collect();
        assert_eq!(distinct.len(), 99);
    }

    #[test]
    fn solve_matches_the_original_tests() {
        assert_eq!(solve(&challenge(31, 3)), 1866);
        assert_eq!(solve(&challenge(60, 2)), 3604);
        assert_eq!(solve(&challenge(32, 3)), 1926);
    }

    #[test]
    fn every_table_answer_is_exact() {
        for c in table() {
            let (d3, d0) = (i64::from(c.d3), i64::from(c.d0));
            let (lower, upper) = (i64::from(c.lower), i64::from(c.upper));
            // The division by 4 has no remainder, so the integer result is the exact integral.
            assert_eq!(d3 * (upper.pow(4) - lower.pow(4)) % 4, 0, "{c:?}");
            assert_eq!(solve(c), 60 * d3 + 2 * d0, "{c:?}");
        }
    }

    #[test]
    fn solve_never_overflows() {
        let max = Challenge {
            d3: u16::MAX,
            d0: u16::MAX,
            lower: 0,
            upper: u16::MAX,
        };
        assert_eq!(solve(&max), i64::MAX);
        let min = Challenge {
            lower: u16::MAX,
            upper: 0,
            ..max
        };
        assert_eq!(solve(&min), i64::MIN);
        // Reversed limits flip the sign.
        let reversed = Challenge {
            d3: 31,
            d0: 3,
            lower: 4,
            upper: 2,
        };
        assert_eq!(solve(&reversed), -1866);
    }

    #[test]
    fn is_known_accepts_only_table_entries() {
        assert!(is_known(&challenge(64, 2)));
        assert!(is_known(&challenge(4, 4)));
        assert!(!is_known(&challenge(65, 2)));
        assert!(!is_known(&challenge(5, 4)));
        assert!(!is_known(&Challenge {
            lower: 1,
            ..challenge(2, 2)
        }));
    }

    #[test]
    fn random_challenge_comes_from_the_table_and_covers_it() {
        let mut rng = rand::rng();
        let mut seen = HashSet::new();
        for _ in 0..20_000 {
            let c = random_challenge(&mut rng);
            assert!(is_known(&c));
            seen.insert(c);
        }
        // 20 000 draws from 99 entries: missing one has probability ~99·e^-202.
        assert_eq!(seen.len(), 99);
    }
}
