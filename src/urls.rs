//! URL rules for the crawl: which links count, what "the same host" means, and where the sitemap is.

use url::Url;

/// Resolves `href`, found on the page at `base`, to an absolute `http` or `https` URL without its
/// `#fragment`. Answers `None` for links the crawler does not check: in-page anchors, `mailto:`,
/// `tel:`, `javascript:` and other non-web schemes, and references that do not parse.
pub fn resolve_link(base: &str, href: &str) -> Option<String> {
    if href.starts_with('#') {
        return None;
    }
    let mut url = Url::parse(base).ok()?.join(href).ok()?;
    if url.scheme() != "http" && url.scheme() != "https" {
        return None;
    }
    if url.host_str().is_none_or(str::is_empty) {
        return None;
    }
    url.set_fragment(None);
    Some(url.into())
}

/// `url` up to its first `#`.
pub fn strip_fragment(url: &str) -> &str {
    url.split('#').next().unwrap_or(url)
}

/// The host and port of an absolute URL, such as `example.com` or `localhost:8080`. Scheme is left
/// out, so `http://example.com/` and `https://example.com/` share a host. Empty if `url` does not
/// parse.
pub fn host_of(url: &str) -> String {
    let Ok(parsed) = Url::parse(url) else {
        return String::new();
    };
    let host = parsed.host_str().unwrap_or("");
    match parsed.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_string(),
    }
}

/// The `/robots.txt` URL at the root of `url`'s site.
pub fn robots_url(url: &str) -> Option<String> {
    resolve_link(url, "/robots.txt")
}

/// The `/sitemap.xml` URL at the root of `start`'s site.
pub fn sitemap_url(start: &str) -> Option<String> {
    resolve_link(start, "/sitemap.xml")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn some(s: &str) -> Option<String> {
        Some(s.to_string())
    }

    #[test]
    fn relative_links_resolve_against_the_page_and_lose_their_fragment() {
        let base = "https://example.com/blog/post.html?x=1";
        assert_eq!(resolve_link(base, "other.html#top"), some("https://example.com/blog/other.html"));
        assert_eq!(resolve_link(base, "../about"), some("https://example.com/about"));
        assert_eq!(resolve_link(base, "/"), some("https://example.com/"));
        assert_eq!(resolve_link(base, "//cdn.example.net/a"), some("https://cdn.example.net/a"));
        assert_eq!(resolve_link(base, "?page=2"), some("https://example.com/blog/post.html?page=2"));
    }

    #[test]
    fn anchors_and_non_web_schemes_are_not_checked() {
        let base = "https://example.com/";
        assert_eq!(resolve_link(base, "#section"), None);
        assert_eq!(resolve_link(base, "mailto:hi@example.com"), None);
        assert_eq!(resolve_link(base, "tel:+15555550100"), None);
        assert_eq!(resolve_link(base, "javascript:void(0)"), None);
        assert_eq!(resolve_link(base, "ftp://example.com/file"), None);
        assert_eq!(resolve_link(base, "http://[bad"), None);
    }

    #[test]
    fn host_comparison_keeps_the_port_and_ignores_the_scheme() {
        assert_eq!(host_of("https://Example.com/a"), "example.com");
        assert_eq!(host_of("http://example.com:80/"), host_of("https://example.com/"));
        assert_eq!(host_of("http://localhost:8080/x"), "localhost:8080");
        assert_ne!(host_of("http://localhost:8080/x"), host_of("http://127.0.0.1:8080/x"));
        assert_eq!(host_of("not a url"), "");
    }

    #[test]
    fn the_sitemap_lives_at_the_site_root() {
        assert_eq!(sitemap_url("https://example.com/deep/page?q=1"), some("https://example.com/sitemap.xml"));
        assert_eq!(sitemap_url("http://localhost:4000/"), some("http://localhost:4000/sitemap.xml"));
        assert_eq!(strip_fragment("https://example.com/a#b#c"), "https://example.com/a");
    }
}
