//! `GET /sitemap.xml` and `GET /robots.txt` (design §6).

use axum::extract::State;
use axum::http::header;
use axum::response::IntoResponse;

use super::TEXT_PLAIN;
use crate::state::AppState;

/// Paths listed in the sitemap, in order (appended to `PUBLIC_BASE_URL`; `""` is the homepage).
pub const SITEMAP_PATHS: [&str; 5] = ["", "/resume", "/contact", "/my-setup", "/talks"];

/// `GET /sitemap.xml`: `application/xml` urlset with one `<url><loc>` per page.
pub async fn sitemap(State(state): State<AppState>) -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "application/xml")],
        sitemap_xml(&state.config.public_base_url),
    )
}

/// `GET /robots.txt`: allow everything and point to the sitemap.
pub async fn robots(State(state): State<AppState>) -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, TEXT_PLAIN)],
        robots_txt(&state.config.public_base_url),
    )
}

/// The sitemap document for `base_url` (no trailing slash).
#[must_use]
pub fn sitemap_xml(base_url: &str) -> String {
    let mut xml = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">",
    );
    for path in SITEMAP_PATHS {
        xml.push_str("<url><loc>");
        xml.push_str(&xml_escape(&format!("{base_url}{path}")));
        xml.push_str("</loc></url>");
    }
    xml.push_str("</urlset>\n");
    xml
}

/// The robots.txt body for `base_url` (no trailing slash).
#[must_use]
pub fn robots_txt(base_url: &str) -> String {
    format!("User-agent: *\nAllow: /\nSitemap: {base_url}/sitemap.xml\n")
}

/// Escapes the five XML special characters.
fn xml_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sitemap_lists_pages_in_order() {
        assert_eq!(
            sitemap_xml("https://kozak.in"),
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
             <urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\
             <url><loc>https://kozak.in</loc></url>\
             <url><loc>https://kozak.in/resume</loc></url>\
             <url><loc>https://kozak.in/contact</loc></url>\
             <url><loc>https://kozak.in/my-setup</loc></url>\
             <url><loc>https://kozak.in/talks</loc></url>\
             </urlset>\n"
        );
    }

    #[test]
    fn sitemap_escapes_the_base_url() {
        assert!(
            sitemap_xml("https://a.test/?x=1&y=<2>")
                .contains("https://a.test/?x=1&amp;y=&lt;2&gt;/resume")
        );
    }

    #[test]
    fn robots_points_to_the_sitemap() {
        assert_eq!(
            robots_txt("http://localhost:8080"),
            "User-agent: *\nAllow: /\nSitemap: http://localhost:8080/sitemap.xml\n"
        );
    }
}
