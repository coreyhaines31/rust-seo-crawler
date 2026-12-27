//! Reads the SEO fields and links out of one HTML page.
//!
//! This is a tag scanner, not a full HTML parser: it finds `<title>`, `<meta name="description">`,
//! `<meta name="robots">`, `<link rel="canonical">`, `<h1>` and `<a href>` the way browsers
//! tokenize them, skips comments, `<script>` and `<style>` bodies, and ignores everything else.

use crate::robots::{has_noindex, ROBOTS_AGENT};

/// What the crawler reads from one HTML page. Empty strings mean the page did not have the field.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PageMeta {
    pub title: String,
    pub description: String,
    pub canonical: String,
    /// Whether the page has an `<h1>` element.
    pub has_h1: bool,
    /// Whether a `<meta name="robots">` (or one named for the crawler) says `noindex` or `none`.
    pub noindex: bool,
    /// `href` values of `<a>` elements in document order, entity-decoded and not yet resolved.
    pub links: Vec<String>,
}

/// One attribute of a tag: the name lowercased, the value entity-decoded.
struct Attr {
    name: String,
    value: String,
}

/// Extracts the title, meta description, canonical URL, h1, robots meta and links from `src`.
pub fn parse_html(src: &str) -> PageMeta {
    let src = src.as_bytes();
    // ASCII lowercasing keeps byte offsets, so `low` finds tags and `src` supplies values.
    let low = src.to_ascii_lowercase();
    let mut meta = PageMeta::default();
    let mut seen_title = false;
    let mut seen_description = false;
    let mut seen_canonical = false;
    let n = src.len();
    let mut i = 0;
    while i < n {
        if low[i] != b'<' {
            i += 1;
            continue;
        }
        if low[i..].starts_with(b"<!--") {
            i = after(&low, b"-->", i + 4);
            continue;
        }
        let name_end = scan_name(&low, i + 1);
        if name_end == i + 1 {
            i += 1;
            continue;
        }
        let name = &low[i + 1..name_end];
        let tag_end = tag_close(&low, name_end);
        if name == b"script" || name == b"style" {
            let close = [b"</".as_slice(), name].concat();
            i = after(&low, &close, tag_end);
            continue;
        }
        if name == b"title" {
            let text_end = find_from(&low, b"</title", tag_end).unwrap_or(n);
            if !seen_title && tag_end < text_end {
                meta.title = clean_text(&lossy(&src[tag_end + 1..text_end]));
                seen_title = true;
            }
            i = text_end;
            continue;
        }
        match name {
            b"h1" => meta.has_h1 = true,
            b"a" => {
                let attrs = parse_attrs(src, &low, name_end, tag_end);
                if let Some(href) = attr_value(&attrs, "href") {
                    let h = href.trim();
                    if !h.is_empty() {
                        meta.links.push(h.to_string());
                    }
                }
            }
            b"meta" => {
                let attrs = parse_attrs(src, &low, name_end, tag_end);
                let meta_name = attr_value(&attrs, "name").unwrap_or("").trim().to_ascii_lowercase();
                let content = attr_value(&attrs, "content").unwrap_or("");
                if meta_name == "description" && !seen_description {
                    meta.description = clean_text(content);
                    seen_description = true;
                }
                if (meta_name == "robots" || meta_name == ROBOTS_AGENT) && has_noindex(content) {
                    meta.noindex = true;
                }
            }
            b"link" if !seen_canonical => {
                let attrs = parse_attrs(src, &low, name_end, tag_end);
                if has_token(attr_value(&attrs, "rel").unwrap_or(""), "canonical") {
                    if let Some(href) = attr_value(&attrs, "href") {
                        meta.canonical = href.trim().to_string();
                        seen_canonical = true;
                    }
                }
            }
            _ => {}
        }
        i = tag_end + 1;
    }
    meta
}

/// Decodes HTML character references: `&#NN;`, `&#xHH;`, and the common named entities. Anything
/// else, including a named entity without its `;`, is left as written.
pub fn decode_entities(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let used = decode_one(rest, &mut out).unwrap_or_else(|| {
            out.push('&');
            1
        });
        rest = &rest[used..];
    }
    out.push_str(rest);
    out
}

/// Decodes the character reference at the start of `s` (which begins with `&`) into `out`, and
/// answers how many bytes it used. `None`, with `out` untouched, when `s` does not start with one.
fn decode_one(s: &str, out: &mut String) -> Option<usize> {
    let body = &s[1..];
    if let Some(num) = body.strip_prefix('#') {
        let (digits, radix, prefix) = match num.strip_prefix(['x', 'X']) {
            Some(hex) => (hex, 16, "&#x".len()),
            None => (num, 10, "&#".len()),
        };
        let len = digits.bytes().take_while(|b| char::from(*b).is_digit(radix)).count();
        if len == 0 {
            return None;
        }
        let code = u32::from_str_radix(&digits[..len], radix).unwrap_or(0);
        out.push(char::from_u32(code).filter(|c| *c != '\0').unwrap_or('\u{FFFD}'));
        return Some(prefix + len + usize::from(digits[len..].starts_with(';')));
    }
    let end = body.find(';')?;
    let text = NAMED_ENTITIES.iter().find(|(name, _)| *name == &body[..end])?.1;
    out.push_str(text);
    Some(end + "&;".len())
}

/// Named references the decoder knows. Pages rarely use others in titles, descriptions and URLs.
const NAMED_ENTITIES: &[(&str, &str)] = &[
    ("amp", "&"),
    ("lt", "<"),
    ("gt", ">"),
    ("quot", "\""),
    ("apos", "'"),
    ("nbsp", "\u{a0}"),
    ("copy", "©"),
    ("reg", "®"),
    ("trade", "™"),
    ("hellip", "…"),
    ("mdash", "—"),
    ("ndash", "–"),
    ("lsquo", "‘"),
    ("rsquo", "’"),
    ("ldquo", "“"),
    ("rdquo", "”"),
    ("laquo", "«"),
    ("raquo", "»"),
    ("middot", "·"),
    ("bull", "•"),
    ("euro", "€"),
    ("pound", "£"),
    ("yen", "¥"),
    ("cent", "¢"),
    ("sect", "§"),
    ("deg", "°"),
    ("times", "×"),
    ("divide", "÷"),
];

/// `bytes` as text, with invalid UTF-8 replaced.
fn lossy(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// The offset of the next `needle` at or after `from`.
fn find_from(s: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if from >= s.len() {
        return None;
    }
    s[from..].windows(needle.len()).position(|w| w == needle).map(|at| from + at)
}

/// The offset just past the next `needle` at or after `from`, or the end of `s`.
fn after(s: &[u8], needle: &[u8], from: usize) -> usize {
    match find_from(s, needle, from) {
        Some(at) => (at + needle.len()).min(s.len()),
        None => s.len(),
    }
}

/// The end of a tag name that starts at `from`: an ASCII letter, then letters and digits.
fn scan_name(s: &[u8], from: usize) -> usize {
    if from >= s.len() || !s[from].is_ascii_alphabetic() {
        return from;
    }
    from + s[from..].iter().take_while(|c| c.is_ascii_alphanumeric()).count()
}

/// The offset of the `>` that closes the tag, skipping `>` inside quoted values. The end of `s`
/// if the tag never closes.
fn tag_close(s: &[u8], from: usize) -> usize {
    let mut quote = 0u8;
    for (j, &c) in s.iter().enumerate().skip(from) {
        if quote != 0 {
            if c == quote {
                quote = 0;
            }
        } else if c == b'"' || c == b'\'' {
            quote = c;
        } else if c == b'>' {
            return j;
        }
    }
    s.len()
}

/// Whether `c` separates attributes.
fn is_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | b'\r' | 0x0c)
}

/// Reads the attributes between the tag name (ending at `from`) and the closing `>` at `end`.
fn parse_attrs(src: &[u8], low: &[u8], from: usize, end: usize) -> Vec<Attr> {
    let mut attrs = Vec::new();
    let mut j = from;
    while j < end {
        let c = low[j];
        if is_space(c) || c == b'/' {
            j += 1;
            continue;
        }
        let name_start = j;
        while j < end && !is_space(low[j]) && low[j] != b'=' && low[j] != b'/' {
            j += 1;
        }
        let name = lossy(&low[name_start..j]);
        while j < end && is_space(low[j]) {
            j += 1;
        }
        if j >= end || low[j] != b'=' {
            attrs.push(Attr { name, value: String::new() });
            continue;
        }
        j += 1;
        while j < end && is_space(low[j]) {
            j += 1;
        }
        let (value_start, value_end);
        if j < end && (low[j] == b'"' || low[j] == b'\'') {
            let q = low[j];
            value_start = j + 1;
            let mut k = value_start;
            while k < end && low[k] != q {
                k += 1;
            }
            value_end = k;
            j = (k + 1).min(end);
        } else {
            value_start = j;
            let mut k = j;
            while k < end && !is_space(low[k]) {
                k += 1;
            }
            value_end = k;
            j = k;
        }
        let value = decode_entities(&lossy(&src[value_start..value_end]));
        attrs.push(Attr { name, value });
    }
    attrs
}

/// The value of the first attribute called `name`.
fn attr_value<'a>(attrs: &'a [Attr], name: &str) -> Option<&'a str> {
    attrs.iter().find(|a| a.name == name).map(|a| a.value.as_str())
}

/// Whether the space-separated list `list` contains `token`, ignoring ASCII case.
fn has_token(list: &str, token: &str) -> bool {
    list.split(' ').any(|part| part.trim().eq_ignore_ascii_case(token))
}

/// Decodes entities and collapses runs of ASCII whitespace into single spaces.
fn clean_text(raw: &str) -> String {
    decode_entities(raw)
        .split(|c: char| c.is_ascii() && is_space(c as u8))
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_title_description_canonical_and_links_from_a_typical_page() {
        let page = parse_html(
            r#"<!doctype html>
<html><head>
  <TITLE>  Pricing &amp;
    Plans </TITLE>
  <meta content='Simple &quot;fair&quot; pricing' NAME="Description">
  <link href="https://example.com/pricing" rel="alternate canonical">
</head><body>
  <a class="nav" href="/about">About</a>
  <A HREF=/contact>Contact</A>
  <a href="/docs?a=1&amp;b=2" title="x > y">Docs</a>
</body></html>"#,
        );
        assert_eq!(page.title, "Pricing & Plans");
        assert_eq!(page.description, "Simple \"fair\" pricing");
        assert_eq!(page.canonical, "https://example.com/pricing");
        assert_eq!(page.links, ["/about", "/contact", "/docs?a=1&b=2"]);
    }

    #[test]
    fn ignores_links_inside_comments_scripts_and_styles() {
        let page = parse_html(
            r#"<!-- <a href="/commented">old</a> <title>Old</title> -->
<script>var s = '<a href="/from-script">'; if (a < b) {}</script>
<style>a[href="/from-style"] { color: red }</style>
<a href="/real">Real</a>"#,
        );
        assert_eq!(page.links, ["/real"]);
        assert_eq!(page.title, "");
    }

    #[test]
    fn missing_fields_stay_empty_and_the_first_title_and_description_win() {
        let page = parse_html(
            r#"<title></title><title>Second</title>
<meta name="description" content="">
<meta name="description" content="Later">
<link rel="stylesheet" href="/site.css">
<a name="anchor-only">no href</a><a href="">empty</a><a href="  /spaced  ">s</a>"#,
        );
        assert_eq!(page.title, "");
        assert_eq!(page.description, "");
        assert_eq!(page.canonical, "");
        assert_eq!(page.links, ["/spaced"]);
    }

    #[test]
    fn survives_truncated_markup() {
        assert_eq!(parse_html("<title>Cut off").title, "Cut off");
        assert_eq!(parse_html("<a href=\"/x").links, ["/x"]);
        assert!(parse_html("<").links.is_empty());
        assert!(parse_html("<!-- never closed <a href=\"/x\">").links.is_empty());
        assert!(parse_html("<a href=\"/é").links == ["/é"]);
    }

    #[test]
    fn finds_an_h1_anywhere_in_the_body_but_not_in_comments_or_scripts() {
        assert!(parse_html("<body><header><H1 class=\"hero\">Hi</H1></header></body>").has_h1);
        assert!(!parse_html("<h2>Only h2</h2><!-- <h1>old</h1> --><script>'<h1>'</script><h10>").has_h1);
    }

    #[test]
    fn robots_meta_tags_that_say_noindex_or_none_mark_the_page_noindex() {
        assert!(parse_html("<meta name=\"robots\" content=\"index, NoIndex , follow\">").noindex);
        assert!(parse_html("<meta name=ROBOTS content=none>").noindex);
        assert!(parse_html("<meta name=\"rust-seo-crawler\" content=\"noindex\">").noindex);
        // Tags for other crawlers, other directives and other meta names do not count.
        assert!(!parse_html("<meta name=\"googlebot\" content=\"noindex\">").noindex);
        assert!(!parse_html("<meta name=\"robots\" content=\"nofollow, noarchive\">").noindex);
        assert!(!parse_html("<meta name=\"description\" content=\"noindex\">").noindex);
    }

    #[test]
    fn character_references_decode_and_unknown_ones_stay() {
        assert_eq!(decode_entities("Caf&eacute; &amp; &#233;&#xE9; &#x1F600;"), "Caf&eacute; & éé 😀");
        assert_eq!(decode_entities("a&b=c&amp d &#;"), "a&b=c&amp d &#;");
        assert_eq!(decode_entities("&lt;h1&gt; &copy; 2026&nbsp;x"), "<h1> © 2026\u{a0}x");
        assert_eq!(clean_text(" One\n\t two&#32;&#32;three "), "One two three");
    }
}
