//! Crawls one website, respecting robots.txt, and reports the SEO basics: titles, descriptions,
//! canonicals, h1s, noindex pages, duplicate titles, broken links and sitemap problems.
//!
//! This is the Rust version of [blood-seo-crawler](https://github.com/coreyhaines31/blood-seo-crawler).

pub mod crawl;
pub mod extract;
pub mod report;
pub mod robots;
pub mod sitemap;
pub mod urls;

pub use crawl::{
    crawl, is_broken, is_success, BlockedUrl, BrokenLink, DuplicateTitle, Fetch, Options, PageReport, Report, RobotsReport,
    SitemapFailure, SitemapReport, USER_AGENT,
};
pub use extract::{parse_html, PageMeta};
pub use report::{exit_status, to_json, to_text};
pub use robots::{has_noindex, header_noindex, parse_robots, Robots, RobotsRule, ROBOTS_AGENT};
pub use sitemap::{parse_sitemap, Sitemap, SitemapError};
pub use urls::{host_of, resolve_link, robots_url, sitemap_url, strip_fragment};
