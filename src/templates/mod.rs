//! Askama template support shared by every HTML page: the [`Layout`] context of `templates/base.html`, the
//! [`Page`] enum behind the active nav item, the `asset` filter and [`render`].
//!
//! # Conventions
//!
//! - Templates live in `templates/` (`askama.toml`): `base.html` (layout), `partials/*.html` (nav, sidebar,
//!   footer), `pages/*.html` (one per page, `{% extends "base.html" %}`), `error.html` (standalone).
//! - A page template struct has a `layout: Layout` field; the base template and the partials read
//!   `layout.current`, `layout.age`, … from it.
//! - Asset URLs are written as **`{{ "css/main.css"|asset }}`**: the [`filters::asset`] filter maps a path
//!   relative to `assets/` to its cache-busted URL (`/assets/css/main.css?v=<hash>`, [`crate::assets::asset_url`]).
//!   The template module that declares a template struct must have `filters` in scope
//!   (`use crate::templates::filters;`). A unit test checks that every `"…"|asset` literal in `templates/` names
//!   an embedded file.
//! - [`render`] renders and then strips the `<body>` whitespace the way production's Latte `{block|strip}` does
//!   ([`minify`]), so templates stay indented while the served markup matches production.
//! - Templates contain no inline `<script>`, no `style=` and no `on*=` attributes (design §8.1).

pub mod minify;

use askama::Template;
use axum::response::Html;
use jiff::Timestamp;

use crate::assets;
use crate::clock::{Clock, prague};
use crate::domain::age::{age_on, experience_years};
use crate::error::AppError;

/// Path of the frontend bundle in the asset namespace (`frontend/dist/app.js`, see [`assets::Frontend`]).
pub const APP_JS: &str = "js/app.js";

/// The pages of the main navigation (and their order in it).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    /// About me, `/`.
    Home,
    /// Resumé, `/resume`.
    Resume,
    /// Contact me, `/contact`.
    Contact,
    /// My setup, `/my-setup`.
    MySetup,
    /// Talks, `/talks`.
    Talks,
}

/// One item of the main navigation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NavItem {
    /// The page the item links to.
    pub page: Page,
    /// Link target.
    pub href: &'static str,
    /// Ionicons class of the icon.
    pub icon: &'static str,
    /// Link text.
    pub label: &'static str,
}

/// The navigation in production order (facts.md §Pages).
pub const NAV: [NavItem; 5] = [
    NavItem {
        page: Page::Home,
        href: "/",
        icon: "icon-user",
        label: "ABOUT ME",
    },
    NavItem {
        page: Page::Resume,
        href: "/resume",
        icon: "icon-user",
        label: "RESUMÉ",
    },
    NavItem {
        page: Page::Contact,
        href: "/contact",
        icon: "icon-pencil",
        label: "CONTACT",
    },
    NavItem {
        page: Page::MySetup,
        href: "/my-setup",
        icon: "icon-notebook",
        label: "MY SETUP",
    },
    NavItem {
        page: Page::Talks,
        href: "/talks",
        icon: "icon-speech",
        label: "TALKS",
    },
];

/// Context of `templates/base.html` and its partials.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    /// The page being rendered (its nav item gets class `active`).
    pub current: Page,
    /// Age in whole years (sidebar).
    pub age: i16,
    /// Years of experience, age − 18 (sidebar).
    pub experience: i16,
    /// Current year in Europe/Prague (footer).
    pub year: i16,
    /// URL of the frontend bundle, `None` while it is not embedded (no `<script>` tag then, so no 404).
    pub app_js: Option<String>,
}

impl Layout {
    /// The layout for `current` at the clock's current time.
    #[must_use]
    pub fn new(current: Page, clock: &dyn Clock) -> Self {
        Self::at(current, clock.now())
    }

    /// The layout for `current` at instant `now`.
    #[must_use]
    pub fn at(current: Page, now: Timestamp) -> Self {
        let today = prague().to_datetime(now).date();
        let age = age_on(today);
        Self {
            current,
            age,
            experience: experience_years(age),
            year: today.year(),
            app_js: assets::version_of(APP_JS).map(|_| assets::asset_url(APP_JS)),
        }
    }

    /// The navigation items in order.
    #[must_use]
    pub fn nav(&self) -> &'static [NavItem] {
        &NAV
    }
}

/// Renders `template` to an HTML response body, with the `<body>` whitespace stripped like production.
///
/// # Errors
///
/// A rendering failure becomes [`AppError::Internal`] (logged, never shown to the client).
pub fn render<T: Template>(template: &T) -> Result<Html<String>, AppError> {
    template
        .render()
        .map(|html| Html(minify::strip_body(&html)))
        .map_err(|err| AppError::Internal(format!("template rendering failed: {err}")))
}

/// Custom Askama filters (bring into scope with `use crate::templates::filters;`).
pub mod filters {
    use std::fmt::Display;

    /// `{{ "css/main.css"|asset }}` → `/assets/css/main.css?v=<first 10 hex of sha256>`.
    ///
    /// An unknown path yields `/assets/<path>` (which 404s) and a warning; the template unit test catches it.
    ///
    /// # Errors
    ///
    /// Never fails; the `Result` is required by Askama.
    #[askama::filter_fn]
    pub fn asset<T: Display>(path: T, _: &dyn askama::Values) -> askama::Result<String> {
        Ok(crate::assets::asset_url(&path.to_string()))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::path::{Path, PathBuf};

    use super::*;

    fn template_files(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                template_files(&path, out);
            } else {
                out.push(path);
            }
        }
    }

    /// Every `"<path>"|asset` literal in `templates/`.
    fn asset_references() -> Vec<(PathBuf, String)> {
        let mut files = Vec::new();
        template_files(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("templates"),
            &mut files,
        );
        let mut refs = Vec::new();
        for file in files {
            let source = std::fs::read_to_string(&file).unwrap();
            for (idx, _) in source.match_indices("\"|asset") {
                let before = &source[..idx];
                let start = before.rfind('"').unwrap() + 1;
                refs.push((file.clone(), before[start..].to_owned()));
            }
        }
        refs
    }

    #[test]
    fn every_template_asset_reference_exists() {
        let refs = asset_references();
        assert!(refs.len() >= 10, "found only {refs:?}");
        for (file, path) in refs {
            assert!(
                assets::version_of(&path).is_some(),
                "{} references unknown asset {path:?}",
                file.display()
            );
        }
    }

    #[test]
    fn layout_uses_prague_date() {
        // 2026-12-31 23:30 UTC is already 2027-01-01 in Prague.
        let layout = Layout::at(Page::Home, "2026-12-31T23:30:00Z".parse().unwrap());
        assert_eq!(layout.year, 2027);
        let layout = Layout::at(Page::Home, "2026-12-10T12:00:00Z".parse().unwrap());
        assert_eq!((layout.age, layout.experience, layout.year), (35, 17, 2026));
        // The day before the birthday (21 April) in Prague.
        let layout = Layout::at(Page::Home, "2027-04-20T21:59:00Z".parse().unwrap());
        assert_eq!(layout.age, 35);
        let layout = Layout::at(Page::Home, "2027-04-20T22:00:00Z".parse().unwrap());
        assert_eq!(layout.age, 36);
    }

    #[test]
    fn app_js_is_absent_until_the_bundle_exists() {
        let layout = Layout::at(Page::Home, Timestamp::UNIX_EPOCH);
        assert_eq!(
            layout.app_js.is_some(),
            assets::version_of(APP_JS).is_some()
        );
    }

    #[test]
    fn nav_has_five_pages_in_order() {
        let labels: Vec<_> = NAV.iter().map(|item| item.label).collect();
        assert_eq!(
            labels,
            ["ABOUT ME", "RESUMÉ", "CONTACT", "MY SETUP", "TALKS"]
        );
    }

    #[test]
    fn asset_filter_returns_versioned_url() {
        #[derive(Template)]
        #[template(source = r#"{{ "css/main.css"|asset }}"#, ext = "html")]
        struct T;
        assert_eq!(T.render().unwrap(), assets::asset_url("css/main.css"));
    }
}
