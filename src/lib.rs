//! Crawls one website, respecting robots.txt, and reports the SEO basics: titles, descriptions,
//! canonicals, h1s, noindex pages, duplicate titles, broken links and sitemap problems.
//!
//! This is the Rust version of [blood-seo-crawler](https://github.com/coreyhaines31/blood-seo-crawler).

pub mod urls;

pub use urls::{host_of, resolve_link, robots_url, sitemap_url, strip_fragment};
