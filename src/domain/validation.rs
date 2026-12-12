//! Field validation of the contact form (design §7): exact messages of the original site, all fields checked.
//!
//! Like the form library of the original site, each field reports at most one error — the first rule it fails, in the order
//! of the table in design §7 — but every field is checked, so the visitor sees all problems at once.

use serde::Serialize;

/// Maximum length of the name, in Unicode scalar values.
pub const NAME_MAX_CHARS: usize = 200;
/// Maximum length of the e-mail address, in Unicode scalar values.
pub const EMAIL_MAX_CHARS: usize = 200;
/// Minimum length of the message, in Unicode scalar values.
pub const CONTENT_MIN_CHARS: usize = 5;
/// Maximum length of the message, in Unicode scalar values.
pub const CONTENT_MAX_CHARS: usize = 2000;
/// Largest accepted captcha answer.
pub const CAPTCHA_ANSWER_MAX: u32 = 999_999;

/// Name longer than [`NAME_MAX_CHARS`].
pub const MSG_NAME_TOO_LONG: &str = "Name can have at most 200 characters.";
/// E-mail longer than [`EMAIL_MAX_CHARS`].
pub const MSG_EMAIL_TOO_LONG: &str = "E-mail can have at most 200 characters.";
/// E-mail that does not look like an address.
pub const MSG_EMAIL_INVALID: &str = "Please enter a valid e-mail address.";
/// Empty message.
pub const MSG_CONTENT_REQUIRED: &str = "Write something.";
/// Message shorter than [`CONTENT_MIN_CHARS`].
pub const MSG_CONTENT_TOO_SHORT: &str = "Your message has to be at least 5 characters long";
/// Message longer than [`CONTENT_MAX_CHARS`].
pub const MSG_CONTENT_TOO_LONG: &str = "Your message can have at most 2000 characters.";
/// Empty captcha answer.
pub const MSG_CAPTCHA_REQUIRED: &str = "Please calculate definite integral";
/// Captcha answer that is not an integer in `0..=999999`.
pub const MSG_CAPTCHA_NOT_IN_RANGE: &str = "Really?";
/// Control characters in the name or e-mail; also the generic message for unparseable request bodies.
pub const MSG_INVALID_INPUT: &str = "Invalid form input data. Please try again.";

/// A form field that can carry an error. Serializes as the JSON field name of the request body.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Field {
    /// `name`
    Name,
    /// `email`
    Email,
    /// `content`
    Content,
    /// `captcha_answer`
    CaptchaAnswer,
}

/// One field error of the `422` response: `{"field":"content","message":"Write something."}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct FieldError {
    /// The field the error belongs to.
    pub field: Field,
    /// The exact message shown under the field.
    pub message: &'static str,
}

/// The validated form fields of a contact request (captcha token and honeypot are checked elsewhere).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ContactInput {
    /// Sender's name (optional).
    pub name: String,
    /// Sender's e-mail address (optional).
    pub email: String,
    /// The message (required).
    pub content: String,
    /// The visitor's result of the integral, as typed.
    pub captcha_answer: String,
}

/// A contact request whose fields passed validation; strings are trimmed.
///
/// `Debug` prints lengths only, so a log line can never leak what a visitor wrote.
#[derive(Clone, PartialEq, Eq)]
pub struct ValidContact {
    /// Trimmed name, possibly empty.
    pub name: String,
    /// Trimmed e-mail address, possibly empty.
    pub email: String,
    /// Trimmed message, 5–2000 characters.
    pub content: String,
    /// The captcha answer, `0..=999999`.
    pub captcha_answer: u32,
}

impl std::fmt::Debug for ValidContact {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ValidContact")
            .field("name_len", &self.name.chars().count())
            .field("email_len", &self.email.chars().count())
            .field("content_len", &self.content.chars().count())
            .field("captcha_answer", &self.captcha_answer)
            .finish()
    }
}

impl ContactInput {
    /// Trims every field and validates it (design §7).
    ///
    /// # Errors
    /// Every field error found, in field order (name, email, content, captcha answer), one per field at most.
    pub fn validate(&self) -> Result<ValidContact, Vec<FieldError>> {
        let name = self.name.trim();
        let email = self.email.trim();
        let content = self.content.trim();
        let answer = self.captcha_answer.trim();

        let mut errors = Vec::new();
        let mut fail = |field, message| errors.push(FieldError { field, message });

        if let Err(message) = check_name(name) {
            fail(Field::Name, message);
        }
        if let Err(message) = check_email(email) {
            fail(Field::Email, message);
        }
        if let Err(message) = check_content(content) {
            fail(Field::Content, message);
        }
        let captcha_answer = match parse_captcha_answer(answer) {
            Ok(value) => value,
            Err(message) => {
                fail(Field::CaptchaAnswer, message);
                0
            }
        };

        if errors.is_empty() {
            Ok(ValidContact {
                name: name.to_owned(),
                email: email.to_owned(),
                content: content.to_owned(),
                captcha_answer,
            })
        } else {
            Err(errors)
        }
    }
}

fn check_name(name: &str) -> Result<(), &'static str> {
    if has_control(name) {
        return Err(MSG_INVALID_INPUT);
    }
    if name.chars().count() > NAME_MAX_CHARS {
        return Err(MSG_NAME_TOO_LONG);
    }
    Ok(())
}

fn check_email(email: &str) -> Result<(), &'static str> {
    if has_control(email) {
        return Err(MSG_INVALID_INPUT);
    }
    if email.chars().count() > EMAIL_MAX_CHARS {
        return Err(MSG_EMAIL_TOO_LONG);
    }
    if !email.is_empty() && !is_plausible_email(email) {
        return Err(MSG_EMAIL_INVALID);
    }
    Ok(())
}

fn check_content(content: &str) -> Result<(), &'static str> {
    let len = content.chars().count();
    if len == 0 {
        Err(MSG_CONTENT_REQUIRED)
    } else if len < CONTENT_MIN_CHARS {
        Err(MSG_CONTENT_TOO_SHORT)
    } else if len > CONTENT_MAX_CHARS {
        Err(MSG_CONTENT_TOO_LONG)
    } else {
        Ok(())
    }
}

/// Parses the (trimmed) captcha answer: ASCII digits only — no sign, no inner spaces, no decimal point — with a
/// value of at most [`CAPTCHA_ANSWER_MAX`]. Leading zeros are accepted.
fn parse_captcha_answer(answer: &str) -> Result<u32, &'static str> {
    if answer.is_empty() {
        return Err(MSG_CAPTCHA_REQUIRED);
    }
    if !answer.bytes().all(|b| b.is_ascii_digit()) {
        return Err(MSG_CAPTCHA_NOT_IN_RANGE);
    }
    // Digits only, so the only parse failure is overflow, which is out of range too.
    match answer.parse::<u32>() {
        Ok(value) if value <= CAPTCHA_ANSWER_MAX => Ok(value),
        _ => Err(MSG_CAPTCHA_NOT_IN_RANGE),
    }
}

/// `true` when `value` contains a control character (Unicode category Cc, incl. `\n`, `\r`, `\t`, DEL).
fn has_control(value: &str) -> bool {
    value.chars().any(char::is_control)
}

/// Exactly one `@`, a non-empty local and domain part, no whitespace anywhere.
fn is_plausible_email(email: &str) -> bool {
    if email.chars().any(char::is_whitespace) {
        return false;
    }
    let mut parts = email.split('@');
    matches!(
        (parts.next(), parts.next(), parts.next()),
        (Some(local), Some(domain), None) if !local.is_empty() && !domain.is_empty()
    )
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    fn input(name: &str, email: &str, content: &str, answer: &str) -> ContactInput {
        ContactInput {
            name: name.to_owned(),
            email: email.to_owned(),
            content: content.to_owned(),
            captcha_answer: answer.to_owned(),
        }
    }

    fn errors(input: &ContactInput) -> Vec<(Field, &'static str)> {
        input
            .validate()
            .unwrap_err()
            .into_iter()
            .map(|e| (e.field, e.message))
            .collect()
    }

    #[test]
    fn valid_input_is_trimmed() {
        let valid = input("  Jan ", " jan@example.com\t", "\n Hello there \n", " 42 ")
            .validate()
            .unwrap();
        assert_eq!(
            valid,
            ValidContact {
                name: "Jan".to_owned(),
                email: "jan@example.com".to_owned(),
                content: "Hello there".to_owned(),
                captcha_answer: 42,
            }
        );
    }

    #[test]
    fn name_and_email_are_optional() {
        let valid = input("", "", "Hello", "0").validate().unwrap();
        assert_eq!(valid.name, "");
        assert_eq!(valid.email, "");
        assert_eq!(valid.captcha_answer, 0);
    }

    #[test]
    fn content_rules() {
        let only = |content: &str| errors(&input("", "", content, "1"));
        assert_eq!(only(""), vec![(Field::Content, MSG_CONTENT_REQUIRED)]);
        assert_eq!(only("   \n "), vec![(Field::Content, MSG_CONTENT_REQUIRED)]);
        assert_eq!(only("abcd"), vec![(Field::Content, MSG_CONTENT_TOO_SHORT)]);
        assert_eq!(
            only(&"x".repeat(2001)),
            vec![(Field::Content, MSG_CONTENT_TOO_LONG)]
        );
        assert!(input("", "", &"x".repeat(2000), "1").validate().is_ok());
        assert!(input("", "", "abcde", "1").validate().is_ok());
        // Characters, not bytes: five two-byte characters are enough, 2000 of them are still fine.
        assert!(input("", "", "ěščřž", "1").validate().is_ok());
        assert!(input("", "", &"ž".repeat(2000), "1").validate().is_ok());
        // Newlines inside the message are fine.
        assert!(input("", "", "line 1\nline 2", "1").validate().is_ok());
    }

    #[test]
    fn name_rules() {
        let only = |name: &str| errors(&input(name, "", "Hello", "1"));
        assert_eq!(
            only(&"n".repeat(201)),
            vec![(Field::Name, MSG_NAME_TOO_LONG)]
        );
        assert!(input(&"ň".repeat(200), "", "Hello", "1").validate().is_ok());
        assert_eq!(only("Jan\nNovák"), vec![(Field::Name, MSG_INVALID_INPUT)]);
        assert_eq!(only("Jan\u{7f}"), vec![(Field::Name, MSG_INVALID_INPUT)]);
        assert_eq!(only("Jan\u{0}"), vec![(Field::Name, MSG_INVALID_INPUT)]);
    }

    #[test]
    fn email_rules() {
        let only = |email: &str| errors(&input("", email, "Hello", "1"));
        for bad in ["foo", "a b@c.d", "@c.d", "a@", "a@b@c", "@", "a@b\u{a0}c"] {
            assert_eq!(
                only(bad),
                vec![(Field::Email, MSG_EMAIL_INVALID)],
                "{bad:?}"
            );
        }
        assert_eq!(only("a@b\nc"), vec![(Field::Email, MSG_INVALID_INPUT)]);
        let long = format!("{}@example.com", "a".repeat(190));
        assert_eq!(only(&long), vec![(Field::Email, MSG_EMAIL_TOO_LONG)]);
        for good in ["a@b", "jan.novak+web@example.com", "žluťoučký@kůň.cz"] {
            assert!(input("", good, "Hello", "1").validate().is_ok(), "{good:?}");
        }
    }

    #[test]
    fn captcha_answer_rules() {
        let only = |answer: &str| errors(&input("", "", "Hello", answer));
        assert_eq!(only(""), vec![(Field::CaptchaAnswer, MSG_CAPTCHA_REQUIRED)]);
        assert_eq!(
            only("  "),
            vec![(Field::CaptchaAnswer, MSG_CAPTCHA_REQUIRED)]
        );
        for bad in [
            "-1",
            "1000000",
            "12a",
            "+5",
            "1 2",
            "1.0",
            "١٢",
            "99999999999999999999",
        ] {
            assert_eq!(
                only(bad),
                vec![(Field::CaptchaAnswer, MSG_CAPTCHA_NOT_IN_RANGE)],
                "{bad:?}"
            );
        }
        for (good, value) in [("0", 0), ("999999", 999_999), ("007", 7), (" 31 ", 31)] {
            assert_eq!(
                input("", "", "Hello", good)
                    .validate()
                    .unwrap()
                    .captcha_answer,
                value
            );
        }
    }

    #[test]
    fn all_field_errors_are_collected_in_field_order() {
        let all = errors(&input(&"n".repeat(201), "foo", "", "x"));
        assert_eq!(
            all,
            vec![
                (Field::Name, MSG_NAME_TOO_LONG),
                (Field::Email, MSG_EMAIL_INVALID),
                (Field::Content, MSG_CONTENT_REQUIRED),
                (Field::CaptchaAnswer, MSG_CAPTCHA_NOT_IN_RANGE),
            ]
        );
    }

    #[test]
    fn field_error_serializes_with_snake_case_field() {
        let error = FieldError {
            field: Field::CaptchaAnswer,
            message: MSG_CAPTCHA_REQUIRED,
        };
        assert_eq!(
            serde_json::to_string(&error).unwrap(),
            r#"{"field":"captcha_answer","message":"Please calculate definite integral"}"#
        );
    }

    #[test]
    fn debug_hides_values() {
        let valid = input("Jan", "jan@example.com", "secret plans", "42")
            .validate()
            .unwrap();
        let debug = format!("{valid:?}");
        assert!(!debug.contains("secret"));
        assert!(!debug.contains("jan@"));
    }
}
