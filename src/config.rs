//! Runtime configuration read from environment variables (design §5).
//!
//! [`Config::from_env`] delegates to [`Config::from_map`], so tests build a configuration from a plain
//! `HashMap` and never touch the process environment. Secrets are wrapped in [`Secret`], whose `Debug`
//! output is `"[redacted]"`, so `format!("{config:?}")` is safe to log.

use std::collections::HashMap;
use std::fmt;
use std::net::SocketAddr;

/// Minimum length of `CAPTCHA_SECRET` in bytes.
pub const MIN_CAPTCHA_SECRET_LEN: usize = 32;

const DEFAULT_LISTEN_ADDR: &str = "0.0.0.0:8080";
const DEFAULT_METRICS_ADDR: &str = "0.0.0.0:9090";
const DEFAULT_PUBLIC_BASE_URL: &str = "https://kozak.in";

/// Deployment environment selected by `APP_ENV`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppEnv {
    /// Strict mode: all secrets are required.
    Production,
    /// Local development: missing secrets get safe fallbacks.
    Development,
}

impl AppEnv {
    /// Returns `true` for [`AppEnv::Development`].
    #[must_use]
    pub fn is_development(self) -> bool {
        self == Self::Development
    }
}

/// A value that must never appear in logs. `Debug` prints `"[redacted]"`.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret<T>(T);

impl<T> Secret<T> {
    /// Wraps a secret value.
    pub fn new(value: T) -> Self {
        Self(value)
    }

    /// Returns the secret value. Call sites should be few and obvious.
    pub fn expose(&self) -> &T {
        &self.0
    }
}

impl<T> fmt::Debug for Secret<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[redacted]")
    }
}

/// Application configuration (design §5).
#[derive(Debug, Clone)]
pub struct Config {
    /// `APP_ENV`.
    pub app_env: AppEnv,
    /// `LISTEN_ADDR`: public HTTP listener.
    pub listen_addr: SocketAddr,
    /// `METRICS_ADDR`: Prometheus listener; `None` when the variable is set to an empty string.
    pub metrics_addr: Option<SocketAddr>,
    /// `PUBLIC_BASE_URL` without a trailing slash, e.g. `https://kozak.in`.
    pub public_base_url: String,
    /// `CAPTCHA_SECRET`: HMAC key (raw bytes of the variable, or random in development).
    pub captcha_secret: Secret<Vec<u8>>,
    /// `DISCORD_WEBHOOK_URL`; `None` only in development.
    pub discord_webhook_url: Option<Secret<String>>,
    /// `TRUSTED_CLIENT_IP_HEADER`; `None` when unset or empty (the TCP peer address is used).
    pub trusted_client_ip_header: Option<String>,
    /// `ALLOW_INSECURE_BASE_URL=true`: an `http://` `PUBLIC_BASE_URL` is accepted in production (e2e only).
    pub allow_insecure_base_url: bool,
    /// `ALLOW_INSECURE_WEBHOOK=true`: an `http://` `DISCORD_WEBHOOK_URL` is accepted in production (e2e only).
    pub allow_insecure_webhook: bool,
}

/// Invalid configuration. Every variant names the offending variable; none contains a secret value.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConfigError {
    /// A required variable is missing or empty.
    #[error("{0} is required")]
    Missing(&'static str),
    /// `APP_ENV` is neither `production` nor `development`.
    #[error("APP_ENV must be \"production\" or \"development\", got {0:?}")]
    InvalidAppEnv(String),
    /// An address variable does not parse as `ip:port`.
    #[error("{var} is not a valid socket address (ip:port): {value:?}")]
    InvalidAddr {
        /// Variable name.
        var: &'static str,
        /// The rejected value (addresses are not secret).
        value: String,
    },
    /// `PUBLIC_BASE_URL` has a wrong scheme or a trailing slash.
    #[error("PUBLIC_BASE_URL {reason}: {value:?}")]
    InvalidPublicBaseUrl {
        /// What is wrong.
        reason: &'static str,
        /// The rejected value (not secret).
        value: String,
    },
    /// `CAPTCHA_SECRET` is shorter than [`MIN_CAPTCHA_SECRET_LEN`] bytes.
    #[error("CAPTCHA_SECRET must be at least {MIN_CAPTCHA_SECRET_LEN} bytes, got {0}")]
    CaptchaSecretTooShort(usize),
    /// `DISCORD_WEBHOOK_URL` does not use `https://` (production without `ALLOW_INSECURE_WEBHOOK=true`).
    #[error("DISCORD_WEBHOOK_URL must start with https://")]
    InsecureWebhookUrl,
    /// A boolean flag is neither `true`, `false` nor empty.
    #[error("{var} must be \"true\" or \"false\", got {value:?}")]
    InvalidBool {
        /// Variable name.
        var: &'static str,
        /// The rejected value (flags are not secret).
        value: String,
    },
    /// `TRUSTED_CLIENT_IP_HEADER` is not a valid HTTP header name.
    #[error("TRUSTED_CLIENT_IP_HEADER is not a valid header name: {0:?}")]
    InvalidHeaderName(String),
}

impl ConfigError {
    /// Name of the environment variable the error is about.
    #[must_use]
    pub fn variable(&self) -> &'static str {
        match self {
            Self::Missing(var) | Self::InvalidAddr { var, .. } | Self::InvalidBool { var, .. } => {
                var
            }
            Self::InvalidAppEnv(_) => "APP_ENV",
            Self::InvalidPublicBaseUrl { .. } => "PUBLIC_BASE_URL",
            Self::CaptchaSecretTooShort(_) => "CAPTCHA_SECRET",
            Self::InsecureWebhookUrl => "DISCORD_WEBHOOK_URL",
            Self::InvalidHeaderName(_) => "TRUSTED_CLIENT_IP_HEADER",
        }
    }
}

impl Config {
    /// Reads the configuration from the process environment.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] naming the first invalid variable.
    pub fn from_env() -> Result<Self, ConfigError> {
        // Non-UTF-8 values are skipped, i.e. treated as unset; validation then reports them.
        let vars: HashMap<String, String> = std::env::vars_os()
            .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)))
            .collect();
        Self::from_map(&vars)
    }

    /// Builds and validates the configuration from a map of variables.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] naming the first invalid variable.
    pub fn from_map(vars: &HashMap<String, String>) -> Result<Self, ConfigError> {
        let get = |name: &str| vars.get(name).map(String::as_str);

        let app_env = match get("APP_ENV").unwrap_or("production") {
            "production" => AppEnv::Production,
            "development" => AppEnv::Development,
            other => return Err(ConfigError::InvalidAppEnv(other.to_owned())),
        };

        let listen_addr = parse_addr(
            "LISTEN_ADDR",
            get("LISTEN_ADDR").unwrap_or(DEFAULT_LISTEN_ADDR),
        )?;
        let metrics_addr = match get("METRICS_ADDR").unwrap_or(DEFAULT_METRICS_ADDR) {
            "" => None,
            value => Some(parse_addr("METRICS_ADDR", value)?),
        };

        // Escape hatches for the e2e compose stack, which runs a production build against plain-HTTP
        // localhost and a mock Discord server. Both must be set explicitly; production never sets them.
        let allow_insecure_base_url =
            parse_bool("ALLOW_INSECURE_BASE_URL", get("ALLOW_INSECURE_BASE_URL"))?;
        let allow_insecure_webhook =
            parse_bool("ALLOW_INSECURE_WEBHOOK", get("ALLOW_INSECURE_WEBHOOK"))?;

        let public_base_url = get("PUBLIC_BASE_URL").unwrap_or(DEFAULT_PUBLIC_BASE_URL);
        validate_public_base_url(
            public_base_url,
            app_env.is_development() || allow_insecure_base_url,
        )?;

        let captcha_secret = match get("CAPTCHA_SECRET").filter(|s| !s.is_empty()) {
            Some(secret) if secret.len() < MIN_CAPTCHA_SECRET_LEN => {
                return Err(ConfigError::CaptchaSecretTooShort(secret.len()));
            }
            Some(secret) => secret.as_bytes().to_vec(),
            None if app_env.is_development() => {
                let mut bytes = vec![0_u8; MIN_CAPTCHA_SECRET_LEN];
                rand::fill(&mut bytes[..]);
                bytes
            }
            None => return Err(ConfigError::Missing("CAPTCHA_SECRET")),
        };

        let discord_webhook_url = match get("DISCORD_WEBHOOK_URL").filter(|s| !s.is_empty()) {
            Some(url)
                if app_env == AppEnv::Production
                    && !allow_insecure_webhook
                    && !url.starts_with("https://") =>
            {
                return Err(ConfigError::InsecureWebhookUrl);
            }
            Some(url) => Some(Secret::new(url.to_owned())),
            None if app_env.is_development() => None,
            None => return Err(ConfigError::Missing("DISCORD_WEBHOOK_URL")),
        };

        let trusted_client_ip_header = match get("TRUSTED_CLIENT_IP_HEADER").map(str::trim) {
            None | Some("") => None,
            Some(name) if is_header_name(name) => Some(name.to_owned()),
            Some(name) => return Err(ConfigError::InvalidHeaderName(name.to_owned())),
        };

        Ok(Self {
            app_env,
            listen_addr,
            metrics_addr,
            public_base_url: public_base_url.to_owned(),
            captcha_secret: Secret::new(captcha_secret),
            discord_webhook_url,
            trusted_client_ip_header,
            allow_insecure_base_url,
            allow_insecure_webhook,
        })
    }
}

/// Parses a boolean flag: unset, empty or `false` → `false`, `true` → `true`, anything else is an error
/// (a typo such as `ture` must not silently fall back to the safe default nobody asked for).
fn parse_bool(var: &'static str, value: Option<&str>) -> Result<bool, ConfigError> {
    match value.map(str::trim) {
        None | Some("" | "false") => Ok(false),
        Some("true") => Ok(true),
        Some(other) => Err(ConfigError::InvalidBool {
            var,
            value: other.to_owned(),
        }),
    }
}

fn parse_addr(var: &'static str, value: &str) -> Result<SocketAddr, ConfigError> {
    value.parse().map_err(|_| ConfigError::InvalidAddr {
        var,
        value: value.to_owned(),
    })
}

/// Validates `PUBLIC_BASE_URL`; `allow_http` is true in development or with `ALLOW_INSECURE_BASE_URL=true`.
fn validate_public_base_url(url: &str, allow_http: bool) -> Result<(), ConfigError> {
    let invalid = |reason| {
        Err(ConfigError::InvalidPublicBaseUrl {
            reason,
            value: url.to_owned(),
        })
    };
    let host = if let Some(rest) = url.strip_prefix("https://") {
        rest
    } else if let Some(rest) = url.strip_prefix("http://") {
        if !allow_http {
            return invalid("must start with https:// in production");
        }
        rest
    } else {
        return invalid("must start with https:// (or http:// in development)");
    };
    if host.is_empty() {
        return invalid("has no host");
    }
    if url.ends_with('/') {
        return invalid("must not end with a slash");
    }
    if url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return invalid("must not contain whitespace");
    }
    Ok(())
}

/// RFC 9110 token characters, which is what an HTTP header name may consist of.
fn is_header_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    const SECRET: &str = "test-secret-0123456789abcdefghijklmnop";
    const WEBHOOK: &str = "https://discord.invalid/api/webhooks/1/test-token";

    fn prod_vars() -> HashMap<String, String> {
        HashMap::from([
            ("CAPTCHA_SECRET".to_owned(), SECRET.to_owned()),
            ("DISCORD_WEBHOOK_URL".to_owned(), WEBHOOK.to_owned()),
        ])
    }

    fn with(mut vars: HashMap<String, String>, key: &str, value: &str) -> HashMap<String, String> {
        vars.insert(key.to_owned(), value.to_owned());
        vars
    }

    fn without(mut vars: HashMap<String, String>, key: &str) -> HashMap<String, String> {
        vars.remove(key);
        vars
    }

    #[test]
    fn production_defaults_with_secret_and_webhook() {
        let config = Config::from_map(&prod_vars()).unwrap();
        assert_eq!(config.app_env, AppEnv::Production);
        assert_eq!(config.listen_addr, "0.0.0.0:8080".parse().unwrap());
        assert_eq!(config.metrics_addr, Some("0.0.0.0:9090".parse().unwrap()));
        assert_eq!(config.public_base_url, "https://kozak.in");
        assert_eq!(config.captcha_secret.expose().as_slice(), SECRET.as_bytes());
        assert_eq!(config.discord_webhook_url.unwrap().expose(), WEBHOOK);
        assert_eq!(config.trusted_client_ip_header, None);
    }

    #[test]
    fn missing_captcha_secret_in_production_is_an_error() {
        let err = Config::from_map(&without(prod_vars(), "CAPTCHA_SECRET")).unwrap_err();
        assert_eq!(err, ConfigError::Missing("CAPTCHA_SECRET"));
        assert!(err.to_string().contains("CAPTCHA_SECRET"));
        assert_eq!(err.variable(), "CAPTCHA_SECRET");
    }

    #[test]
    fn empty_captcha_secret_in_production_is_an_error() {
        let err = Config::from_map(&with(prod_vars(), "CAPTCHA_SECRET", "")).unwrap_err();
        assert_eq!(err, ConfigError::Missing("CAPTCHA_SECRET"));
    }

    #[test]
    fn short_captcha_secret_is_an_error() {
        let short = "a".repeat(31);
        let err = Config::from_map(&with(prod_vars(), "CAPTCHA_SECRET", &short)).unwrap_err();
        assert_eq!(err, ConfigError::CaptchaSecretTooShort(31));
        assert_eq!(err.variable(), "CAPTCHA_SECRET");
        assert!(!err.to_string().contains(&short));
    }

    #[test]
    fn short_captcha_secret_is_an_error_in_development_too() {
        let vars = HashMap::from([
            ("APP_ENV".to_owned(), "development".to_owned()),
            ("CAPTCHA_SECRET".to_owned(), "short".to_owned()),
        ]);
        let err = Config::from_map(&vars).unwrap_err();
        assert_eq!(err, ConfigError::CaptchaSecretTooShort(5));
    }

    #[test]
    fn exactly_32_byte_secret_is_ok() {
        let vars = with(prod_vars(), "CAPTCHA_SECRET", &"b".repeat(32));
        assert!(Config::from_map(&vars).is_ok());
    }

    #[test]
    fn http_webhook_in_production_is_an_error() {
        let vars = with(
            prod_vars(),
            "DISCORD_WEBHOOK_URL",
            "http://discord.invalid/hook",
        );
        let err = Config::from_map(&vars).unwrap_err();
        assert_eq!(err, ConfigError::InsecureWebhookUrl);
        assert_eq!(err.variable(), "DISCORD_WEBHOOK_URL");
        assert!(!err.to_string().contains("discord.invalid"));
    }

    #[test]
    fn missing_webhook_in_production_is_an_error() {
        let err = Config::from_map(&without(prod_vars(), "DISCORD_WEBHOOK_URL")).unwrap_err();
        assert_eq!(err, ConfigError::Missing("DISCORD_WEBHOOK_URL"));
    }

    #[test]
    fn development_without_secret_gets_random_32_byte_secret() {
        let vars = HashMap::from([("APP_ENV".to_owned(), "development".to_owned())]);
        let first = Config::from_map(&vars).unwrap();
        let second = Config::from_map(&vars).unwrap();
        assert_eq!(first.app_env, AppEnv::Development);
        assert_eq!(first.captcha_secret.expose().len(), 32);
        assert_ne!(first.captcha_secret, second.captcha_secret);
        assert!(first.discord_webhook_url.is_none());
    }

    #[test]
    fn development_allows_http_webhook_and_base_url() {
        let vars = HashMap::from([
            ("APP_ENV".to_owned(), "development".to_owned()),
            (
                "DISCORD_WEBHOOK_URL".to_owned(),
                "http://127.0.0.1:9999/hook".to_owned(),
            ),
            (
                "PUBLIC_BASE_URL".to_owned(),
                "http://localhost:8080".to_owned(),
            ),
        ]);
        let config = Config::from_map(&vars).unwrap();
        assert_eq!(config.public_base_url, "http://localhost:8080");
        assert!(config.discord_webhook_url.is_some());
    }

    #[test]
    fn invalid_app_env_is_an_error() {
        let err = Config::from_map(&with(prod_vars(), "APP_ENV", "staging")).unwrap_err();
        assert_eq!(err, ConfigError::InvalidAppEnv("staging".to_owned()));
        assert_eq!(err.variable(), "APP_ENV");
    }

    #[test]
    fn empty_metrics_addr_disables_metrics() {
        let config = Config::from_map(&with(prod_vars(), "METRICS_ADDR", "")).unwrap();
        assert_eq!(config.metrics_addr, None);
    }

    #[test]
    fn invalid_metrics_addr_is_an_error() {
        let err = Config::from_map(&with(prod_vars(), "METRICS_ADDR", "9090")).unwrap_err();
        assert_eq!(err.variable(), "METRICS_ADDR");
    }

    #[test]
    fn invalid_listen_addr_is_an_error() {
        for value in ["localhost:8080", "0.0.0.0", "", "0.0.0.0:99999"] {
            let err = Config::from_map(&with(prod_vars(), "LISTEN_ADDR", value)).unwrap_err();
            assert_eq!(
                err,
                ConfigError::InvalidAddr {
                    var: "LISTEN_ADDR",
                    value: value.to_owned()
                },
                "value {value:?}"
            );
            assert!(err.to_string().contains("LISTEN_ADDR"));
        }
    }

    #[test]
    fn custom_listen_addr_is_used() {
        let config = Config::from_map(&with(prod_vars(), "LISTEN_ADDR", "127.0.0.1:3000")).unwrap();
        assert_eq!(config.listen_addr, "127.0.0.1:3000".parse().unwrap());
    }

    #[test]
    fn public_base_url_with_trailing_slash_is_an_error() {
        let vars = with(prod_vars(), "PUBLIC_BASE_URL", "https://kozak.in/");
        let err = Config::from_map(&vars).unwrap_err();
        assert!(
            matches!(err, ConfigError::InvalidPublicBaseUrl { .. }),
            "{err:?}"
        );
        assert_eq!(err.variable(), "PUBLIC_BASE_URL");
    }

    #[test]
    fn public_base_url_scheme_rules() {
        let http = with(prod_vars(), "PUBLIC_BASE_URL", "http://kozak.in");
        assert!(
            Config::from_map(&http).is_err(),
            "http:// is development only"
        );
        let ftp = with(prod_vars(), "PUBLIC_BASE_URL", "ftp://kozak.in");
        assert!(Config::from_map(&ftp).is_err());
        let bare = with(prod_vars(), "PUBLIC_BASE_URL", "https://");
        assert!(Config::from_map(&bare).is_err());
        let ok = with(prod_vars(), "PUBLIC_BASE_URL", "https://www.kozak.in");
        assert_eq!(
            Config::from_map(&ok).unwrap().public_base_url,
            "https://www.kozak.in"
        );
    }

    #[test]
    fn trusted_client_ip_header_is_validated() {
        let ok = with(prod_vars(), "TRUSTED_CLIENT_IP_HEADER", "CF-Connecting-IP");
        assert_eq!(
            Config::from_map(&ok)
                .unwrap()
                .trusted_client_ip_header
                .as_deref(),
            Some("CF-Connecting-IP")
        );
        let empty = with(prod_vars(), "TRUSTED_CLIENT_IP_HEADER", "");
        assert_eq!(
            Config::from_map(&empty).unwrap().trusted_client_ip_header,
            None
        );
        let bad = with(prod_vars(), "TRUSTED_CLIENT_IP_HEADER", "Bad Header:");
        assert_eq!(
            Config::from_map(&bad).unwrap_err().variable(),
            "TRUSTED_CLIENT_IP_HEADER"
        );
    }

    #[test]
    fn insecure_flags_default_to_false() {
        let config = Config::from_map(&prod_vars()).unwrap();
        assert!(!config.allow_insecure_base_url);
        assert!(!config.allow_insecure_webhook);
    }

    #[test]
    fn allow_insecure_base_url_permits_http_in_production() {
        let vars = with(
            with(prod_vars(), "PUBLIC_BASE_URL", "http://localhost:8080"),
            "ALLOW_INSECURE_BASE_URL",
            "true",
        );
        let config = Config::from_map(&vars).unwrap();
        assert_eq!(config.app_env, AppEnv::Production);
        assert_eq!(config.public_base_url, "http://localhost:8080");
        assert!(config.allow_insecure_base_url);
        assert!(!config.allow_insecure_webhook);
    }

    #[test]
    fn allow_insecure_base_url_false_keeps_https_required() {
        for flag in ["false", ""] {
            let vars = with(
                with(prod_vars(), "PUBLIC_BASE_URL", "http://localhost:8080"),
                "ALLOW_INSECURE_BASE_URL",
                flag,
            );
            let err = Config::from_map(&vars).unwrap_err();
            assert_eq!(err.variable(), "PUBLIC_BASE_URL", "flag {flag:?}");
        }
    }

    #[test]
    fn allow_insecure_base_url_does_not_relax_other_rules() {
        let vars = with(
            with(prod_vars(), "PUBLIC_BASE_URL", "ftp://localhost"),
            "ALLOW_INSECURE_BASE_URL",
            "true",
        );
        assert_eq!(
            Config::from_map(&vars).unwrap_err().variable(),
            "PUBLIC_BASE_URL"
        );
    }

    #[test]
    fn allow_insecure_webhook_permits_http_in_production() {
        let vars = with(
            with(
                prod_vars(),
                "DISCORD_WEBHOOK_URL",
                "http://mock-discord:3000/webhook",
            ),
            "ALLOW_INSECURE_WEBHOOK",
            "true",
        );
        let config = Config::from_map(&vars).unwrap();
        assert_eq!(
            config.discord_webhook_url.unwrap().expose(),
            "http://mock-discord:3000/webhook"
        );
        assert!(config.allow_insecure_webhook);
        assert!(!config.allow_insecure_base_url);
    }

    #[test]
    fn insecure_base_url_flag_does_not_allow_http_webhook() {
        let vars = with(
            with(
                prod_vars(),
                "DISCORD_WEBHOOK_URL",
                "http://mock-discord:3000/webhook",
            ),
            "ALLOW_INSECURE_BASE_URL",
            "true",
        );
        assert_eq!(
            Config::from_map(&vars).unwrap_err(),
            ConfigError::InsecureWebhookUrl
        );
    }

    #[test]
    fn invalid_bool_flag_is_an_error() {
        for var in ["ALLOW_INSECURE_BASE_URL", "ALLOW_INSECURE_WEBHOOK"] {
            let err = Config::from_map(&with(prod_vars(), var, "yes")).unwrap_err();
            assert_eq!(
                err,
                ConfigError::InvalidBool {
                    var,
                    value: "yes".to_owned()
                }
            );
            assert_eq!(err.variable(), var);
            assert!(err.to_string().contains(var));
        }
    }

    #[test]
    fn debug_output_redacts_secrets() {
        let config = Config::from_map(&prod_vars()).unwrap();
        let debug = format!("{config:?}");
        assert!(!debug.contains(SECRET), "{debug}");
        assert!(!debug.contains(WEBHOOK), "{debug}");
        assert!(!debug.contains("discord.invalid"), "{debug}");
        assert!(debug.contains("[redacted]"), "{debug}");
    }
}
