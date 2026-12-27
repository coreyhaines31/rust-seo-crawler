//! Reads the URLs out of a sitemap or a sitemap index (<https://www.sitemaps.org/protocol.html>).

use std::fmt;

use quick_xml::escape::resolve_predefined_entity;
use quick_xml::events::Event;
use quick_xml::Reader;

/// The `<loc>` values of one sitemap file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sitemap {
    /// True for a `<sitemapindex>`, whose `locs` are other sitemaps rather than pages.
    pub is_index: bool,
    pub locs: Vec<String>,
}

/// Why sitemap text could not be read as XML.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SitemapError(String);

impl fmt::Display for SitemapError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for SitemapError {}

/// Parses `src` as sitemap XML. Fails when it is not well-formed XML.
pub fn parse_sitemap(src: &str) -> Result<Sitemap, SitemapError> {
    let mut out = Sitemap::default();
    let mut reader = Reader::from_str(src);
    // Open elements, so a document that stops before closing them is refused.
    let mut depth: usize = 0;
    let mut loc: Option<String> = None;
    loop {
        let event = reader
            .read_event()
            .map_err(|e| SitemapError(format!("{e} at byte {}", reader.error_position())))?;
        match event {
            Event::Start(tag) => {
                depth += 1;
                match tag.local_name().as_ref() {
                    b"sitemapindex" => out.is_index = true,
                    b"loc" => loc = Some(String::new()),
                    _ => {}
                }
            }
            Event::End(tag) => {
                depth = depth.saturating_sub(1);
                if tag.local_name().as_ref() == b"loc" {
                    if let Some(text) = loc.take() {
                        let trimmed = text.trim();
                        if !trimmed.is_empty() {
                            out.locs.push(trimmed.to_string());
                        }
                    }
                }
            }
            Event::Text(text) => {
                if let Some(buf) = loc.as_mut() {
                    buf.push_str(&text.decode().map_err(|e| SitemapError(e.to_string()))?);
                }
            }
            Event::CData(data) => {
                if let Some(buf) = loc.as_mut() {
                    buf.push_str(&String::from_utf8_lossy(&data));
                }
            }
            Event::GeneralRef(reference) => {
                if let Some(buf) = loc.as_mut() {
                    if let Some(ch) = reference.resolve_char_ref().map_err(|e| SitemapError(e.to_string()))? {
                        buf.push(ch);
                    } else {
                        let name = reference.decode().map_err(|e| SitemapError(e.to_string()))?;
                        match resolve_predefined_entity(&name) {
                            Some(text) => buf.push_str(text),
                            None => {
                                buf.push('&');
                                buf.push_str(&name);
                                buf.push(';');
                            }
                        }
                    }
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if depth > 0 {
        return Err(SitemapError("the document ends before its elements are closed".to_string()));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_page_urls_from_a_urlset() {
        let map = parse_sitemap(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">
  <url><loc> https://example.com/ </loc><lastmod>2026-01-01</lastmod></url>
  <url><loc>https://example.com/a?x=1&amp;y=2</loc></url>
  <url><loc><![CDATA[https://example.com/b]]></loc></url>
  <url><loc></loc></url>
  <url><loc>https://example.com/&#99;</loc></url>
</urlset>"#,
        )
        .unwrap();
        assert!(!map.is_index);
        assert_eq!(
            map.locs,
            ["https://example.com/", "https://example.com/a?x=1&y=2", "https://example.com/b", "https://example.com/c"]
        );
    }

    #[test]
    fn recognizes_a_sitemap_index() {
        let map = parse_sitemap(
            r#"<sitemapindex xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">
  <sitemap><loc>https://example.com/sitemap-posts.xml</loc></sitemap>
</sitemapindex>"#,
        )
        .unwrap();
        assert!(map.is_index);
        assert_eq!(map.locs, ["https://example.com/sitemap-posts.xml"]);
    }

    #[test]
    fn rejects_text_that_is_not_xml() {
        assert!(parse_sitemap("<urlset><url><loc>x</loc></url").is_err());
        assert!(parse_sitemap("<urlset><url><loc>x</loc></url>").is_err());
        assert!(parse_sitemap("<urlset><url></urlset>").is_err());
    }
}
