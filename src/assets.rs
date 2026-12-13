//! Static assets embedded in the binary (design §9).
//!
//! Everything under `assets/` (CSS, fonts, images, the thesis PDFs, favicons) is compiled into the binary with
//! rust-embed, and so is the frontend bundle from `frontend/dist/` (design §10), which appears under `js/` (so
//! `frontend/dist/app.js` is `js/app.js`). In debug builds rust-embed reads the files from disk instead, so edits
//! show up without a rebuild. `build.rs` makes release builds notice files added to either folder.
//!
//! [`asset_url`] builds cache-busting URLs (`/assets/<path>?v=<10 hex>`) for templates, [`lookup`] returns a file
//! with everything the HTTP handlers in [`crate::routes::assets`] need (bytes, content type, hashes).

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::LazyLock;

use rust_embed::Embed;

/// URL prefix under which [`Assets`] are served.
pub const URL_PREFIX: &str = "/assets/";

/// Number of hex characters of the SHA-256 used as the `v` query parameter.
pub const VERSION_HEX_LEN: usize = 10;

/// Number of hex characters of the SHA-256 used in the `ETag`.
pub const ETAG_HEX_LEN: usize = 16;

/// The embedded `assets/` directory (nothing excluded).
#[derive(Embed)]
#[folder = "assets/"]
pub struct Assets;

/// Path prefix under which [`Frontend`] files appear in the asset namespace.
pub const FRONTEND_PREFIX: &str = "js/";

/// The embedded frontend bundle, `frontend/dist/` (built by `make frontend`), with paths prefixed by
/// [`FRONTEND_PREFIX`]. Holds only the git placeholder before the first frontend build, which is excluded, so
/// `cargo build` works without Node and the layout then omits the `<script>` tag.
#[derive(Embed)]
#[folder = "frontend/dist/"]
#[prefix = "js/"]
#[exclude = ".gitkeep"]
pub struct Frontend;

/// Looks up an embedded file in the merged namespace: `js/…` in [`Frontend`] first, then [`Assets`].
fn get(path: &str) -> Option<rust_embed::EmbeddedFile> {
    if path.starts_with(FRONTEND_PREFIX)
        && let Some(file) = Frontend::get(path)
    {
        return Some(file);
    }
    Assets::get(path)
}

/// Every path of the merged namespace (a path in both folders is listed once).
fn iter() -> impl Iterator<Item = Cow<'static, str>> {
    Frontend::iter().chain(Assets::iter().filter(|path| Frontend::get(path).is_none()))
}

/// Hashes derived from the SHA-256 of an asset's content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetHashes {
    /// First [`VERSION_HEX_LEN`] lowercase hex characters, used as `?v=`.
    pub version: String,
    /// Quoted `ETag` value: `"` + first [`ETAG_HEX_LEN`] lowercase hex characters + `"`.
    pub etag: String,
}

impl AssetHashes {
    /// Derives the version and the `ETag` from a SHA-256 digest.
    #[must_use]
    pub fn from_sha256(digest: &[u8; 32]) -> Self {
        let hex = to_hex(digest);
        Self {
            version: hex[..VERSION_HEX_LEN].to_owned(),
            etag: format!("\"{}\"", &hex[..ETAG_HEX_LEN]),
        }
    }
}

/// An embedded asset ready to be served.
#[derive(Debug, Clone)]
pub struct Asset {
    /// File content (borrowed from the binary in release builds).
    pub data: Cow<'static, [u8]>,
    /// `Content-Type` header value.
    pub content_type: Cow<'static, str>,
    /// Hashes of the content.
    pub hashes: AssetHashes,
}

/// Hashes of every embedded file, keyed by its path in the merged namespace. Computed once, on first use.
static HASHES: LazyLock<HashMap<String, AssetHashes>> = LazyLock::new(|| {
    iter()
        .filter_map(|path| {
            let file = get(&path)?;
            let hashes = AssetHashes::from_sha256(&file.metadata.sha256_hash());
            Some((path.into_owned(), hashes))
        })
        .collect()
});

/// Returns the versioned URL of an asset: `/assets/<path>?v=<first 10 hex of sha256>`.
///
/// `path` is relative to `assets/` (e.g. `css/main.css`). An unknown path never panics: it logs a warning and
/// returns the unversioned `/assets/<path>`, which then answers 404 (a template test catches such references).
#[must_use]
pub fn asset_url(path: &str) -> String {
    match HASHES.get(path) {
        Some(hashes) => format!("{URL_PREFIX}{path}?v={}", hashes.version),
        None => {
            tracing::warn!(path, "asset_url: unknown asset");
            format!("{URL_PREFIX}{path}")
        }
    }
}

/// Returns the current version hash (`?v=` value) of an asset, or `None` when it does not exist.
#[must_use]
pub fn version_of(path: &str) -> Option<&'static str> {
    HASHES.get(path).map(|hashes| hashes.version.as_str())
}

/// Looks up an asset by its path relative to `assets/`.
///
/// The path must already be validated with [`is_safe_path`]; directories and unknown files return `None`.
#[must_use]
pub fn lookup(path: &str) -> Option<Asset> {
    let file = get(path)?;
    // Hash per request instead of from `HASHES`: identical in release builds (rust-embed precomputes it), and in
    // debug builds a file edited after startup still gets a matching ETag.
    let hashes = AssetHashes::from_sha256(&file.metadata.sha256_hash());
    Some(Asset {
        data: file.data,
        content_type: content_type(path),
        hashes,
    })
}

/// Media types that get `; charset=utf-8` appended.
const TEXT_MEDIA_TYPES: &[&str] = &[
    "application/javascript",
    "application/json",
    "application/xml",
];

/// `Content-Type` for a path, guessed from its extension; text types carry `; charset=utf-8`.
///
/// Unknown extensions are `application/octet-stream`.
#[must_use]
pub fn content_type(path: &str) -> Cow<'static, str> {
    let mime = mime_guess::from_path(path).first_or_octet_stream();
    // mime_guess says `text/javascript` (RFC 9239); design §9 fixes `application/javascript`. Browsers accept both.
    let essence = match mime.essence_str() {
        "text/javascript" => "application/javascript",
        other => other,
    };
    if essence.starts_with("text/") || TEXT_MEDIA_TYPES.contains(&essence) {
        Cow::Owned(format!("{essence}; charset=utf-8"))
    } else {
        Cow::Owned(essence.to_owned())
    }
}

/// Whether a request path (relative to `assets/`, already percent-decoded) is safe to look up.
///
/// Rejects an empty path, a leading `/`, empty segments (`a//b`, trailing `/`), `.` and `..` segments,
/// backslashes and NUL bytes.
#[must_use]
pub fn is_safe_path(path: &str) -> bool {
    !path.is_empty()
        && !path.contains(['\\', '\0'])
        && path
            .split('/')
            .all(|segment| !segment.is_empty() && segment != "." && segment != "..")
}

/// Lowercase hex encoding.
fn to_hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(char::from(DIGITS[usize::from(byte >> 4)]));
        out.push(char::from(DIGITS[usize::from(byte & 0x0f)]));
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    fn is_lower_hex(value: &str) -> bool {
        value
            .chars()
            .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
    }

    #[test]
    fn asset_url_has_ten_lowercase_hex_version() {
        let url = asset_url("css/main.css");
        let version = url.strip_prefix("/assets/css/main.css?v=").unwrap();
        assert_eq!(version.len(), VERSION_HEX_LEN);
        assert!(is_lower_hex(version), "{version}");
    }

    #[test]
    fn asset_url_is_stable_between_calls() {
        assert_eq!(asset_url("css/main.css"), asset_url("css/main.css"));
        assert_eq!(
            asset_url("css/main.css"),
            format!(
                "/assets/css/main.css?v={}",
                version_of("css/main.css").unwrap()
            )
        );
    }

    #[test]
    fn asset_url_of_unknown_path_is_unversioned() {
        assert_eq!(asset_url("css/nope.css"), "/assets/css/nope.css");
        assert_eq!(version_of("css/nope.css"), None);
    }

    #[test]
    fn hashes_match_lookup_and_have_the_right_shape() {
        let asset = lookup("css/main.css").unwrap();
        assert_eq!(asset.hashes.version, version_of("css/main.css").unwrap());
        let etag = asset.hashes.etag.trim_matches('"');
        assert_eq!(asset.hashes.etag.len(), ETAG_HEX_LEN + 2);
        assert_eq!(etag.len(), ETAG_HEX_LEN);
        assert!(etag.starts_with(&asset.hashes.version));
        assert!(is_lower_hex(etag));
    }

    #[test]
    fn hashes_from_known_digest() {
        let mut digest = [0_u8; 32];
        digest[0] = 0xab;
        digest[1] = 0x01;
        digest[7] = 0xff;
        let hashes = AssetHashes::from_sha256(&digest);
        assert_eq!(hashes.version, "ab01000000");
        assert_eq!(hashes.etag, "\"ab010000000000ff\"");
    }

    #[test]
    fn content_types() {
        assert_eq!(content_type("css/main.css"), "text/css; charset=utf-8");
        assert_eq!(content_type("fonts/raleway/x.woff2"), "font/woff2");
        assert_eq!(content_type("fonts/ionicons.svg"), "image/svg+xml");
        assert_eq!(content_type("images/me.png"), "image/png");
        assert_eq!(content_type("files/dp.pdf"), "application/pdf");
        assert_eq!(content_type("favicon.ico"), "image/x-icon");
        assert_eq!(
            content_type("fonts/raleway/OFL.txt"),
            "text/plain; charset=utf-8"
        );
        assert_eq!(
            content_type("js/app.js"),
            "application/javascript; charset=utf-8"
        );
        assert_eq!(content_type("unknown.zzz"), "application/octet-stream");
    }

    #[test]
    fn safe_paths() {
        for path in [
            "css/main.css",
            "favicon.ico",
            "fonts/raleway/OFL.txt",
            "a..b/c",
        ] {
            assert!(is_safe_path(path), "{path}");
        }
        for path in [
            "",
            "/etc/passwd",
            "../Cargo.toml",
            "css/../main.css",
            "css/..",
            "./css/main.css",
            "css//main.css",
            "css/",
            "css\\main.css",
            "css/main.css\0",
        ] {
            assert!(!is_safe_path(path), "{path:?}");
        }
    }

    #[test]
    fn lookup_misses_directories_and_unknown_files() {
        assert!(lookup("css").is_none());
        assert!(lookup("css/nope.css").is_none());
    }

    #[test]
    fn every_embedded_file_is_hashed() {
        assert_eq!(HASHES.len(), iter().count());
        assert!(HASHES.contains_key("favicon.ico"));
        assert!(HASHES.contains_key("files/dp.pdf"));
    }

    #[test]
    fn frontend_placeholder_is_not_embedded() {
        assert!(lookup("js/.gitkeep").is_none());
        assert!(lookup(".gitkeep").is_none());
        assert!(
            iter().all(|path| !path.ends_with(".gitkeep")),
            "a .gitkeep is embedded"
        );
    }

    #[test]
    fn frontend_files_live_under_js() {
        for path in Frontend::iter() {
            assert!(path.starts_with(FRONTEND_PREFIX), "{path}");
            assert!(lookup(&path).is_some(), "{path}");
            assert!(version_of(&path).is_some(), "{path}");
        }
    }

    #[test]
    fn bundle_is_served_when_built() {
        // `make check` builds the bundle first; a bare `cargo test` without it skips this check.
        let Some(file) = Frontend::get("js/app.js") else {
            eprintln!("skipped: frontend/dist/app.js is missing, run `make frontend`");
            return;
        };
        let asset = lookup("js/app.js").unwrap();
        assert_eq!(asset.data, file.data);
        assert_eq!(asset.content_type, "application/javascript; charset=utf-8");
        assert!(asset_url("js/app.js").starts_with("/assets/js/app.js?v="));
    }

    #[test]
    fn no_asset_references_google_fonts() {
        for path in iter() {
            let file = get(&path).unwrap();
            let needle = b"fonts.googleapis.com";
            assert!(
                !file
                    .data
                    .windows(needle.len())
                    .any(|window| window == needle),
                "{path} references fonts.googleapis.com"
            );
        }
    }

    #[test]
    fn raleway_is_self_hosted() {
        let css = lookup("css/raleway.css").unwrap();
        let css = std::str::from_utf8(&css.data).unwrap();
        for font in ["raleway-latin-wght.woff2", "raleway-latin-ext-wght.woff2"] {
            assert!(css.contains(&format!("../fonts/raleway/{font}")), "{font}");
            assert!(lookup(&format!("fonts/raleway/{font}")).is_some(), "{font}");
        }
        assert!(css.contains("font-display: swap"));
        assert!(lookup("fonts/raleway/OFL.txt").is_some());
    }
}
