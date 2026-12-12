//! HTML whitespace minifier: a port of Latte's `WhitespaceMinifier` (HTML mode, one-shot), the filter behind
//! `{block|strip}` in the layout of the original site (git history at 29c0a25).
//!
//! Production wraps the whole `<body>` in `{block|strip}`, so the served markup has whitespace collapsed by these
//! exact rules. Porting them lets the Askama templates stay indented and readable while the rendered body matches
//! the production HTML byte for byte (whitespace between inline elements changes rendering, so "roughly the same"
//! is not good enough).
//!
//! Rules (from Latte 3, `src/Latte/Essential/WhitespaceMinifier.php`):
//! - whitespace runs collapse to one space;
//! - around whitespace-insensitive (block-level) elements whitespace is removed entirely;
//! - a space before an inline opening tag makes whitespace right after it redundant;
//! - a pending space is held across an inline closing tag and materializes after it;
//! - whitespace between attributes collapses to one space, whitespace before `>` is dropped;
//! - the content of `pre`, `textarea`, `script` and `style` passes through verbatim;
//! - comments, doctype, CDATA and processing instructions pass through unchanged.

/// Elements around which whitespace is insignificant and removed entirely (lowercase).
const WHITESPACE_INSENSITIVE: &[&str] = &[
    "address",
    "area",
    "article",
    "aside",
    "base",
    "blockquote",
    "body",
    "br",
    "caption",
    "col",
    "colgroup",
    "dd",
    "details",
    "dialog",
    "div",
    "dl",
    "dt",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "form",
    "frame",
    "frameset",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "head",
    "header",
    "hgroup",
    "hr",
    "html",
    "legend",
    "li",
    "link",
    "main",
    "menu",
    "nav",
    "ol",
    "optgroup",
    "option",
    "p",
    "param",
    "pre",
    "search",
    "section",
    "source",
    "summary",
    "table",
    "tbody",
    "td",
    "tfoot",
    "th",
    "thead",
    "title",
    "tr",
    "track",
    "ul",
];

/// Elements whose content is passed through verbatim.
const RAW_TEXT: &[&str] = &["pre", "textarea", "script", "style"];

/// HTML void elements (Latte `HtmlHelpers::isVoidElement`).
const VOID: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "keygen", "link", "meta", "param",
    "source", "track", "wbr",
];

/// Characters that may follow `<` at the start of a markup token.
fn is_tag_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || matches!(byte, b'_' | b':' | b'/' | b'!' | b'?')
}

fn is_ws(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\r' | b'\n')
}

/// Minifies the content between `<body>` and `</body>` (production strips only the body) and keeps the rest of
/// the document as rendered. Without a body element the whole input is minified.
#[must_use]
pub fn strip_body(html: &str) -> String {
    const OPEN: &str = "<body>";
    const CLOSE: &str = "</body>";
    let (Some(start), Some(end)) = (html.find(OPEN), html.rfind(CLOSE)) else {
        return minify(html);
    };
    let inner_start = start + OPEN.len();
    if end < inner_start {
        return minify(html);
    }
    let mut out = String::with_capacity(html.len());
    out.push_str(&html[..inner_start]);
    out.push('\n');
    out.push_str(&minify(&html[inner_start..end]));
    out.push_str(&html[end..]);
    out
}

/// Minifies an HTML fragment (see the module docs for the rules).
#[must_use]
pub fn minify(html: &str) -> String {
    let mut minifier = Minifier {
        out: String::with_capacity(html.len()),
        pending_space: false,
        suppress_space: true,
    };
    minifier.run(html);
    minifier.out
}

struct Minifier {
    out: String,
    pending_space: bool,
    suppress_space: bool,
}

/// A tag token: `<` `/`? name attrs `>`.
struct Tag<'a> {
    closing: bool,
    name: &'a str,
    attrs: &'a str,
    len: usize,
}

impl Minifier {
    fn run(&mut self, s: &str) {
        let bytes = s.as_bytes();
        let mut pos = 0;
        while pos < bytes.len() {
            if bytes[pos] != b'<' {
                let end = s[pos..].find('<').map_or(s.len(), |i| pos + i);
                self.text(&s[pos..end]);
                pos = end;
                continue;
            }
            if bytes.get(pos + 1).copied().is_some_and(is_tag_start) {
                if let Some(len) = special_len(&s[pos..]) {
                    self.flush_space();
                    self.out.push_str(&s[pos..pos + len]);
                    pos += len;
                    continue;
                }
                if let Some(tag) = parse_tag(&s[pos..]) {
                    pos += tag.len;
                    if let Some(raw) = self.tag(&tag) {
                        pos = self.raw_text(s, pos, raw);
                    }
                    continue;
                }
            }
            // A literal '<' in text, or an unterminated construct degrading to text.
            self.flush_space();
            self.out.push('<');
            self.suppress_space = false;
            pos += 1;
        }
    }

    /// The span between two markup tokens.
    fn text(&mut self, span: &str) {
        let trimmed = span.trim_start_matches(|c: char| c.is_ascii() && is_ws(c as u8));
        if trimmed.is_empty() {
            self.pending_space = self.pending_space || !self.suppress_space;
            return;
        }
        self.pending_space =
            self.pending_space || (!self.suppress_space && trimmed.len() != span.len());
        self.flush_space();
        let body = trimmed.trim_end_matches(|c: char| c.is_ascii() && is_ws(c as u8));
        self.pending_space = body.len() != trimmed.len();
        collapse_into(&mut self.out, body);
        self.suppress_space = false;
    }

    /// Handles a tag; returns the lowercase name when the element's content is raw text.
    fn tag(&mut self, tag: &Tag<'_>) -> Option<&'static str> {
        let lower = tag.name.to_ascii_lowercase();
        if WHITESPACE_INSENSITIVE.contains(&lower.as_str()) {
            self.pending_space = false;
            self.suppress_space = true;
        } else if tag.closing {
            self.suppress_space = false;
        } else if VOID.contains(&lower.as_str()) || tag.attrs.ends_with('/') {
            self.flush_space();
            self.suppress_space = false;
        } else if self.pending_space {
            self.out.push(' ');
            self.pending_space = false;
            self.suppress_space = true;
        }

        self.out.push('<');
        if tag.closing {
            self.out.push('/');
        }
        self.out.push_str(tag.name);
        format_attrs_into(&mut self.out, tag.attrs);
        self.out.push('>');

        if tag.closing {
            None
        } else {
            RAW_TEXT.iter().copied().find(|raw| *raw == lower)
        }
    }

    /// Copies raw text up to and including the closing tag of `raw`; returns the position after it.
    fn raw_text(&mut self, s: &str, pos: usize, raw: &'static str) -> usize {
        let rest = &s[pos..];
        let lower = rest.to_ascii_lowercase();
        let needle = format!("</{raw}");
        let mut from = 0;
        while let Some(found) = lower[from..].find(&needle) {
            let at = from + found;
            let after = at + needle.len();
            let next = lower.as_bytes().get(after).copied();
            if next.is_some_and(|b| is_ws(b) || b == b'/' || b == b'>')
                && let Some(close) = rest[after..].find('>')
            {
                self.out.push_str(&rest[..at]);
                self.out.push_str("</");
                self.out.push_str(&rest[at + 2..after]);
                format_attrs_into(&mut self.out, &rest[after..after + close]);
                self.out.push('>');
                self.pending_space = false;
                self.suppress_space = WHITESPACE_INSENSITIVE.contains(&raw);
                return pos + after + close + 1;
            }
            from = after;
        }
        self.out.push_str(rest);
        s.len()
    }

    fn flush_space(&mut self) {
        if self.pending_space {
            self.out.push(' ');
            self.pending_space = false;
        }
    }
}

/// Length of a comment (`<!-- … -->`), CDATA, `<!…>` declaration or `<?…?>` at the start of `s`.
fn special_len(s: &str) -> Option<usize> {
    if let Some(rest) = s.strip_prefix("<!--") {
        return rest.find("-->").map(|i| 4 + i + 3);
    }
    if let Some(rest) = s.strip_prefix("<![CDATA[") {
        return rest.find("]]>").map(|i| 9 + i + 3);
    }
    if s.starts_with("<!") {
        return s.find('>').map(|i| i + 1);
    }
    if let Some(rest) = s.strip_prefix("<?") {
        return rest.find("?>").map(|i| 2 + i + 2);
    }
    None
}

/// Parses `< /? name attrs >` at the start of `s` (attribute values in quotes may contain `>`).
fn parse_tag(s: &str) -> Option<Tag<'_>> {
    let bytes = s.as_bytes();
    let mut pos = 1;
    let closing = bytes.get(pos) == Some(&b'/');
    if closing {
        pos += 1;
    }
    let name_start = pos;
    let first = *bytes.get(pos)?;
    if !(first.is_ascii_alphabetic() || first == b'_' || first == b':') {
        return None;
    }
    pos += 1;
    while let Some(&b) = bytes.get(pos) {
        if is_ws(b) || b == b'/' || b == b'>' {
            break;
        }
        pos += 1;
    }
    let name = &s[name_start..pos];
    let attrs_start = pos;
    loop {
        match *bytes.get(pos)? {
            b'>' => break,
            quote @ (b'"' | b'\'') => {
                let close = s[pos + 1..].find(char::from(quote))?;
                pos += close + 2;
            }
            _ => pos += 1,
        }
    }
    Some(Tag {
        closing,
        name,
        attrs: &s[attrs_start..pos],
        len: pos + 1,
    })
}

/// Collapses whitespace between attributes (quoted values are kept) and drops trailing whitespace.
fn format_attrs_into(out: &mut String, attrs: &str) {
    let mut formatted = String::with_capacity(attrs.len());
    let mut chars = attrs.char_indices().peekable();
    while let Some((_, c)) = chars.next() {
        if c == '"' || c == '\'' {
            formatted.push(c);
            for (_, inner) in chars.by_ref() {
                formatted.push(inner);
                if inner == c {
                    break;
                }
            }
        } else if c.is_ascii() && is_ws(c as u8) {
            while chars
                .peek()
                .is_some_and(|(_, next)| next.is_ascii() && is_ws(*next as u8))
            {
                chars.next();
            }
            formatted.push(' ');
        } else {
            formatted.push(c);
        }
    }
    out.push_str(formatted.trim_end_matches(' '));
}

/// Appends `text` with every whitespace run replaced by one space.
fn collapse_into(out: &mut String, text: &str) {
    let mut in_ws = false;
    for c in text.chars() {
        if c.is_ascii() && is_ws(c as u8) {
            if !in_ws {
                out.push(' ');
                in_ws = true;
            }
        } else {
            out.push(c);
            in_ws = false;
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn whitespace_around_block_elements_is_removed() {
        assert_eq!(
            minify("<div>\n  <ul>\n    <li> a </li>\n    <li>b</li>\n  </ul>\n</div>\n"),
            "<div><ul><li>a</li><li>b</li></ul></div>"
        );
    }

    #[test]
    fn nav_item_matches_production() {
        let source = r#"<li class="active">
            <a href="/"><i class="icon-user"></i>
                ABOUT ME
            </a>
        </li>"#;
        assert_eq!(
            minify(source),
            r#"<li class="active"><a href="/"><i class="icon-user"></i> ABOUT ME</a></li>"#
        );
    }

    #[test]
    fn spaces_between_inline_elements_are_kept_as_one() {
        // Production: `<span class="tittle">MENU</span> <span class="fa ...">`.
        assert_eq!(
            minify("<button><span>MENU</span>\n   <span\n   class=\"x\"></span></button>"),
            "<button><span>MENU</span> <span class=\"x\"></span></button>"
        );
        assert_eq!(
            minify("<p><span> E-mail</span> <a href=\"m\"> kozak</a>\n</p>"),
            "<p><span>E-mail</span> <a href=\"m\">kozak</a></p>"
        );
        // No space before the inline opening tag: the leading space inside it survives.
        assert_eq!(
            minify("<p><span> Website</span><a href=\"k\"> kozak.in </a></p>"),
            "<p><span>Website</span><a href=\"k\"> kozak.in</a></p>"
        );
    }

    #[test]
    fn void_inline_elements_keep_adjacent_spaces() {
        assert_eq!(
            minify("<p>a <img src=\"x\"> b</p>"),
            "<p>a <img src=\"x\"> b</p>"
        );
        assert_eq!(minify("<p>a<br>\n b</p>"), "<p>a<br>b</p>");
    }

    #[test]
    fn attributes_are_normalized_but_quoted_values_kept() {
        assert_eq!(
            minify("<a\n   target=\"_blank\"\n   href=\"x  y\"  >t</a>"),
            "<a target=\"_blank\" href=\"x  y\">t</a>"
        );
        assert_eq!(minify("<a title='a > b'>t</a>"), "<a title='a > b'>t</a>");
    }

    #[test]
    fn raw_text_elements_pass_through() {
        assert_eq!(
            minify("<div>\n<script src=\"a\">  x  </script>\n<pre> a\n  b </pre>\n</div>"),
            "<div><script src=\"a\">  x  </script><pre> a\n  b </pre></div>"
        );
        assert_eq!(
            minify("<div><script src=\"a\"></script>\n<script src=\"b\"></script></div>"),
            "<div><script src=\"a\"></script> <script src=\"b\"></script></div>"
        );
    }

    #[test]
    fn comments_and_doctype_pass_through() {
        assert_eq!(
            minify("<!doctype html>\n<div> <!-- c --> x</div>"),
            // A comment does not end the suppression started by the block-level <div>.
            "<!doctype html><div><!-- c -->x</div>"
        );
    }

    #[test]
    fn literal_less_than_is_text() {
        assert_eq!(minify("<p>1 < 2</p>"), "<p>1 < 2</p>");
        assert_eq!(minify("<p>a <"), "<p>a <");
    }

    #[test]
    fn unicode_text_is_preserved() {
        assert_eq!(
            minify("<p>  Tomáš\u{a0}Kozák  </p>"),
            "<p>Tomáš\u{a0}Kozák</p>"
        );
    }

    #[test]
    fn strip_body_leaves_the_head_alone() {
        let html = "<html>\n<head>\n  <title>x</title>\n</head>\n<body>\n  <div>\n a </div>\n</body>\n</html>";
        assert_eq!(
            strip_body(html),
            "<html>\n<head>\n  <title>x</title>\n</head>\n<body>\n<div>a</div></body>\n</html>"
        );
        assert_eq!(strip_body("<div> a </div>"), "<div>a</div>");
    }
}
