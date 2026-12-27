//! The crawl: fetch pages on one host breadth-first, check every link they make, then check the
//! sitemap. Requests go out one at a time and never ask for a URL that its host's robots.txt
//! disallows.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::extract::parse_html;
use crate::robots::{header_noindex, parse_robots, Robots, ROBOTS_AGENT};
use crate::sitemap::{parse_sitemap, Sitemap};
use crate::urls::{host_of, resolve_link, robots_url, sitemap_url, strip_fragment};

/// Sent with every request so site owners can recognize the crawler in their logs.
pub const USER_AGENT: &str = "rust-seo-crawler/0.1 (+https://github.com/coreyhaines31/rust-seo-crawler)";

/// Pages larger than this fail with a "body too large" error instead of filling memory.
const MAX_BODY_BYTES: u64 = 5 * 1024 * 1024;

/// How many child sitemaps of a sitemap index are read.
const MAX_CHILD_SITEMAPS: usize = 20;

/// How many redirects are followed to reach the sitemap file itself.
const MAX_SITEMAP_REDIRECTS: usize = 3;

/// How many redirects are followed to reach robots.txt (RFC 9309 asks for at least five).
const MAX_ROBOTS_REDIRECTS: usize = 5;

/// What to crawl and how far.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Options {
    /// An absolute `http` or `https` URL. Only pages on its host are crawled.
    pub start: String,
    /// The crawl stops after fetching this many pages on the host.
    pub max_pages: u64,
    /// Whether links to other hosts are requested to see if they work.
    pub check_external: bool,
    /// At most this many URLs listed in the sitemap are checked.
    pub max_sitemap_urls: u64,
    /// Limit for each phase of each request (connect, headers, body), in milliseconds.
    pub timeout_ms: u64,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            start: String::new(),
            max_pages: 100,
            check_external: true,
            max_sitemap_urls: 500,
            timeout_ms: 10_000,
        }
    }
}

/// The outcome of requesting one URL.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Fetch {
    /// The HTTP status, or 0 when the request failed before a response arrived.
    pub status: u16,
    /// Why the request failed, when `status` is 0.
    pub error: String,
    /// The absolute `Location` of a redirect.
    pub location: String,
}

/// One crawled page on the start host.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PageReport {
    pub url: String,
    pub status: u16,
    pub error: String,
    pub redirect_to: String,
    /// Whether the response was a successful HTML page, the only kind whose fields are read.
    pub is_html: bool,
    pub title: String,
    pub description: String,
    pub canonical: String,
    pub missing_title: bool,
    pub missing_description: bool,
    /// Whether a successful HTML page has no `<h1>`.
    pub missing_h1: bool,
    /// Whether a successful page asks search engines not to index it.
    pub noindex: bool,
    /// Where `noindex` came from: `robots meta`, `X-Robots-Tag`, or both joined by `and`.
    pub noindex_via: String,
    /// How many distinct crawlable links the page has.
    pub links: u64,
}

/// A link target that answered 4xx or 5xx, failed, or redirected nowhere.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BrokenLink {
    pub url: String,
    pub status: u16,
    pub error: String,
    /// The crawled pages that link to `url` (or redirect to it), in the order they were found.
    pub found_on: Vec<String>,
}

/// A URL listed in the sitemap that did not answer 2xx.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SitemapFailure {
    pub url: String,
    pub status: u16,
    pub error: String,
}

/// What happened when the crawler read `/sitemap.xml`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SitemapReport {
    pub url: String,
    /// Whether a sitemap was fetched and parsed.
    pub found: bool,
    pub status: u16,
    /// Why the sitemap could not be read, if it exists but could not be.
    pub error: String,
    pub urls_listed: u64,
    pub urls_checked: u64,
    pub failing: Vec<SitemapFailure>,
}

/// A title that more than one crawled page uses.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DuplicateTitle {
    pub title: String,
    /// The pages with this title, in the order they were crawled.
    pub urls: Vec<String>,
}

/// What happened when the crawler read the start host's `/robots.txt`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RobotsReport {
    pub url: String,
    /// Whether a robots.txt was fetched and read.
    pub found: bool,
    pub status: u16,
    /// Why robots.txt could not be read, when that changed what the crawler may fetch.
    pub error: String,
    /// How many `Allow` and `Disallow` lines apply to the crawler.
    pub rules: u64,
}

/// A URL the crawler did not request because robots.txt disallows it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BlockedUrl {
    pub url: String,
    /// The crawled pages that link to `url`, and the sitemap when it lists `url`.
    pub found_on: Vec<String>,
}

/// Everything one crawl found.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Report {
    pub start: String,
    pub max_pages: u64,
    pub pages: Vec<PageReport>,
    /// Titles shared by two or more successful HTML pages, in the order first crawled.
    pub duplicate_titles: Vec<DuplicateTitle>,
    pub broken_links: Vec<BrokenLink>,
    /// Pages on the host that were linked but not fetched because the page limit was reached.
    pub not_crawled: u64,
    /// Links to other hosts that were found (and checked, unless that was turned off).
    pub external_links: u64,
    pub sitemap: SitemapReport,
    pub robots: RobotsReport,
    /// URLs on any host that robots.txt kept the crawler from requesting, in the order found.
    pub blocked: Vec<BlockedUrl>,
}

/// Whether `status` is 2xx.
pub fn is_success(status: u16) -> bool {
    (200..300).contains(&status)
}

/// Whether a link to a URL with this outcome is broken: the request failed, the server answered
/// 4xx or 5xx, or it redirected without saying where. Redirects with a target are followed, not
/// reported.
pub fn is_broken(f: &Fetch) -> bool {
    if f.status == 0 || f.status >= 400 {
        return true;
    }
    (300..400).contains(&f.status) && f.location.is_empty()
}

/// Crawls the site at `opts.start` and checks its links and sitemap.
pub fn crawl(opts: &Options) -> Report {
    let mut c = Crawler::new(opts.timeout_ms);
    let start = strip_fragment(opts.start.trim()).to_string();
    let site = host_of(&start);
    let mut blocked: Vec<String> = Vec::new();
    let mut queue: Vec<String> = Vec::new();
    let mut queued: HashSet<String> = HashSet::new();
    queued.insert(start.clone());
    if c.may_fetch(&start) {
        queue.push(start.clone());
    } else {
        blocked.push(start.clone());
    }
    let mut next = 0;
    let mut results: HashMap<String, Fetch> = HashMap::new();
    let mut referrers = ListMap::default();
    let mut external: Vec<String> = Vec::new();
    let mut external_seen: HashSet<String> = HashSet::new();
    let mut pages: Vec<PageReport> = Vec::new();

    while next < queue.len() && (pages.len() as u64) < opts.max_pages {
        let url = queue[next].clone();
        next += 1;
        let got = c.fetch(&url, false);
        let mut page = PageReport {
            url: url.clone(),
            status: got.fetch.status,
            error: got.fetch.error.clone(),
            redirect_to: got.fetch.location.clone(),
            is_html: got.is_html && is_success(got.fetch.status),
            ..PageReport::default()
        };
        let mut targets: Vec<String> = Vec::new();
        let mut via: Vec<&str> = Vec::new();
        if page.is_html {
            let meta = parse_html(&got.body);
            page.missing_title = meta.title.is_empty();
            page.missing_description = meta.description.is_empty();
            page.missing_h1 = !meta.has_h1;
            if meta.noindex {
                via.push("robots meta");
            }
            page.title = meta.title;
            page.description = meta.description;
            page.canonical = meta.canonical;
            for href in &meta.links {
                if let Some(t) = resolve_link(&url, href) {
                    push_unique(&mut targets, t);
                }
            }
            page.links = targets.len() as u64;
        }
        if is_success(got.fetch.status) && header_noindex(&got.x_robots, ROBOTS_AGENT) {
            via.push("X-Robots-Tag");
        }
        page.noindex = !via.is_empty();
        page.noindex_via = via.join(" and ");
        if !got.fetch.location.is_empty() {
            push_unique(&mut targets, got.fetch.location.clone());
        }
        for t in targets {
            referrers.push(&t, url.clone());
            if host_of(&t) == site {
                if queued.insert(t.clone()) {
                    if c.may_fetch(&t) {
                        queue.push(t);
                    } else {
                        blocked.push(t);
                    }
                }
            } else if external_seen.insert(t.clone()) {
                external.push(t);
            }
        }
        results.insert(url, got.fetch);
        pages.push(page);
    }

    if opts.check_external {
        for t in &external {
            if c.may_fetch(t) {
                let f = c.fetch(t, true).fetch;
                results.insert(t.clone(), f);
            } else {
                blocked.push(t.clone());
            }
        }
    }

    let broken: Vec<BrokenLink> = referrers
        .iter()
        .filter_map(|(target, found_on)| {
            let f = results.get(target).filter(|f| is_broken(f))?;
            Some(BrokenLink {
                url: target.to_string(),
                status: f.status,
                error: f.error.clone(),
                found_on: found_on.to_vec(),
            })
        })
        .collect();

    let mut by_title = ListMap::default();
    for p in &pages {
        if p.is_html && !p.title.is_empty() {
            by_title.push(&p.title, p.url.clone());
        }
    }
    let duplicate_titles: Vec<DuplicateTitle> = by_title
        .iter()
        .filter(|(_, urls)| urls.len() > 1)
        .map(|(title, urls)| DuplicateTitle { title: title.to_string(), urls: urls.to_vec() })
        .collect();

    let sitemap = c.check_sitemap(&start, opts, &mut results, &mut blocked, &mut referrers);
    let robots = c.hosts.get(&site).map(|rules| rules.report.clone()).unwrap_or_default();
    Report {
        start,
        max_pages: opts.max_pages,
        pages,
        duplicate_titles,
        broken_links: broken,
        not_crawled: (queue.len() - next) as u64,
        external_links: external.len() as u64,
        sitemap,
        robots,
        blocked: blocked.into_iter().map(|b| BlockedUrl { found_on: referrers.get(&b).to_vec(), url: b }).collect(),
    }
}

/// Adds `item` to `items` unless it is already there.
fn push_unique(items: &mut Vec<String>, item: String) {
    if !items.contains(&item) {
        items.push(item);
    }
}

/// Lists of values by key, keeping keys in the order they were first added.
#[derive(Default)]
struct ListMap {
    keys: Vec<String>,
    values: HashMap<String, Vec<String>>,
}

impl ListMap {
    fn push(&mut self, key: &str, value: String) {
        match self.values.get_mut(key) {
            Some(list) => list.push(value),
            None => {
                self.keys.push(key.to_string());
                self.values.insert(key.to_string(), vec![value]);
            }
        }
    }

    fn get(&self, key: &str) -> &[String] {
        self.values.get(key).map(Vec::as_slice).unwrap_or(&[])
    }

    fn iter(&self) -> impl Iterator<Item = (&str, &[String])> {
        self.keys.iter().map(|k| (k.as_str(), self.get(k)))
    }
}

/// A response with the parts the crawler reads.
#[derive(Default)]
struct Fetched {
    fetch: Fetch,
    is_html: bool,
    body: String,
    /// Every `X-Robots-Tag` header value.
    x_robots: Vec<String>,
}

impl From<Fetch> for Fetched {
    fn from(fetch: Fetch) -> Self {
        Fetched { fetch, ..Fetched::default() }
    }
}

/// What one host's robots.txt allows.
#[derive(Clone, Default)]
struct HostRules {
    robots: Robots,
    report: RobotsReport,
    /// When robots.txt could not be fetched at all, the failure every URL on the host gets
    /// instead of a request. `None` when the host answered.
    unreachable: Option<Fetch>,
}

/// The HTTP client and the robots.txt rules of each host asked about so far.
struct Crawler {
    agent: ureq::Agent,
    /// Keyed by [`host_of`].
    hosts: HashMap<String, HostRules>,
}

impl Crawler {
    fn new(timeout_ms: u64) -> Crawler {
        let t = Duration::from_millis(timeout_ms);
        let agent = ureq::Agent::config_builder()
            // Redirects and error statuses are what the crawl reports, so both come back as
            // responses.
            .max_redirects(0)
            .http_status_as_error(false)
            // The crawler talks only to the site it was given and the hosts that site links to.
            .proxy(None)
            .user_agent(USER_AGENT)
            .timeout_connect(Some(t))
            .timeout_recv_response(Some(t))
            .timeout_recv_body(Some(t))
            .timeout_global(Some(t * 3))
            .build()
            .new_agent();
        Crawler { agent, hosts: HashMap::new() }
    }

    /// The robots.txt rules of `url`'s host, fetched the first time the host comes up.
    fn rules_for(&mut self, url: &str) -> &HostRules {
        let host = host_of(url);
        if !self.hosts.contains_key(&host) {
            let rules = self.load_robots(url);
            self.hosts.insert(host.clone(), rules);
        }
        &self.hosts[&host]
    }

    /// Whether robots.txt lets the crawler request `url`. A host whose robots.txt could not be
    /// reached counts as allowed here, and [`Crawler::fetch`] reports that failure for the URL
    /// without a request.
    fn may_fetch(&mut self, url: &str) -> bool {
        let rules = self.rules_for(url);
        rules.unreachable.is_some() || rules.robots.allows(url)
    }

    /// Requests `url` with `GET`, or with the [`Crawler::check`] for links when `link_check`. A
    /// host whose robots.txt could not be reached gets no request: the answer is that failure.
    fn fetch(&mut self, url: &str, link_check: bool) -> Fetched {
        if let Some(failure) = &self.rules_for(url).unreachable {
            return failure.clone().into();
        }
        if link_check {
            self.check(url).into()
        } else {
            self.request(url, false)
        }
    }

    /// Fetches and reads the robots.txt of `url`'s host (RFC 9309 2.3). 2xx gives its rules; 4xx,
    /// or redirects that never end, allow everything; 5xx disallows everything; no response at
    /// all makes the host unreachable.
    fn load_robots(&self, url: &str) -> HostRules {
        let Some(robots_at) = robots_url(url) else {
            return HostRules::default();
        };
        let mut report = RobotsReport { url: robots_at.clone(), ..RobotsReport::default() };
        let mut got = self.request(&robots_at, false);
        let mut hops = 0;
        while hops < MAX_ROBOTS_REDIRECTS && !got.fetch.location.is_empty() {
            got = self.request(&got.fetch.location, false);
            hops += 1;
        }
        let status = got.fetch.status;
        report.status = status;
        if is_success(status) {
            let robots = parse_robots(&got.body, ROBOTS_AGENT);
            report.found = true;
            report.rules = robots.rules.len() as u64;
            return HostRules { robots, report, unreachable: None };
        }
        if status == 0 {
            report.error = got.fetch.error.clone();
            let unreachable =
                Fetch { error: format!("robots.txt could not be fetched: {}", got.fetch.error), ..Fetch::default() };
            return HostRules { robots: Robots::default(), report, unreachable: Some(unreachable) };
        }
        if status >= 500 {
            report.error = format!("robots.txt answered {status}, so every path is treated as disallowed");
            return HostRules { robots: Robots::disallow_all(), report, unreachable: None };
        }
        HostRules { report, ..HostRules::default() }
    }

    /// Checks a link the crawler will not parse: `HEAD`, then `GET` when the server refuses
    /// `HEAD`.
    fn check(&self, url: &str) -> Fetch {
        let head = self.request(url, true).fetch;
        if matches!(head.status, 0 | 405 | 501) {
            return self.request(url, false).fetch;
        }
        head
    }

    /// Requests `url` once, without following redirects. Never fails: a failed request is a
    /// `Fetch` with status 0 and its error.
    fn request(&self, url: &str, head: bool) -> Fetched {
        let method = if head { "HEAD" } else { "GET" };
        let failed = |e: ureq::Error| -> Fetched {
            let error = match e {
                ureq::Error::BodyExceedsLimit(_) => format!("body too large (over {MAX_BODY_BYTES} bytes)"),
                e => e.to_string(),
            };
            Fetch { error: format!("{method} {url}: {error}"), ..Fetch::default() }.into()
        };
        let result = if head { self.agent.head(url).call() } else { self.agent.get(url).call() };
        let mut resp = match result {
            Ok(resp) => resp,
            Err(e) => return failed(e),
        };
        let status = resp.status().as_u16();
        let headers = resp.headers();
        let mut fetch = Fetch { status, ..Fetch::default() };
        if (300..400).contains(&status) {
            if let Some(loc) = headers.get("location").and_then(|v| v.to_str().ok()) {
                fetch.location = resolve_link(url, loc.trim()).unwrap_or_default();
            }
        }
        let content_type = headers.get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_ascii_lowercase();
        let is_html = content_type.contains("text/html") || content_type.contains("application/xhtml");
        let x_robots = headers
            .get_all("x-robots-tag")
            .iter()
            .map(|v| String::from_utf8_lossy(v.as_bytes()).into_owned())
            .collect();
        let body = if head {
            String::new()
        } else {
            match resp.body_mut().with_config().limit(MAX_BODY_BYTES).read_to_vec() {
                Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
                Err(e) => return failed(e),
            }
        };
        Fetched { fetch, is_html, body, x_robots }
    }

    /// Reads `/sitemap.xml` (following a sitemap index one level down) and checks the URLs it
    /// lists, reusing what the crawl already learned about them. URLs robots.txt disallows are
    /// added to `blocked`, with the sitemap as a referrer, instead of being requested.
    fn check_sitemap(
        &mut self,
        start: &str,
        opts: &Options,
        results: &mut HashMap<String, Fetch>,
        blocked: &mut Vec<String>,
        referrers: &mut ListMap,
    ) -> SitemapReport {
        let Some(url) = sitemap_url(start) else {
            return SitemapReport::default();
        };
        let mut report = SitemapReport { url: url.clone(), ..SitemapReport::default() };
        if !self.may_fetch(&url) {
            push_unique(blocked, url);
            report.error = "robots.txt disallows the sitemap".to_string();
            return report;
        }
        let mut got = self.fetch(&url, false);
        let mut hops = 0;
        while hops < MAX_SITEMAP_REDIRECTS && !got.fetch.location.is_empty() {
            let target = got.fetch.location.clone();
            if !self.may_fetch(&target) {
                report.error = format!("the sitemap redirects to {target}, which robots.txt disallows");
                push_unique(blocked, target);
                return report;
            }
            got = self.fetch(&target, false);
            hops += 1;
        }
        report.status = got.fetch.status;
        if got.fetch.status == 404 || got.fetch.status == 410 {
            return report;
        }
        if !is_success(got.fetch.status) {
            report.error = if got.fetch.error.is_empty() {
                format!("sitemap answered {}", got.fetch.status)
            } else {
                got.fetch.error.clone()
            };
            return report;
        }
        let top = match parse_sitemap(&got.body) {
            Ok(top) => top,
            Err(e) => {
                report.error = format!("sitemap is not valid XML: {e}");
                return report;
            }
        };
        report.found = true;
        let locs: Vec<String> = if top.is_index {
            let mut locs = Vec::new();
            for child in top.locs.iter().take(MAX_CHILD_SITEMAPS) {
                if !self.may_fetch(child) {
                    referrers.push(child, url.clone());
                    push_unique(blocked, child.clone());
                    continue;
                }
                let sub = self.fetch(child, false);
                let parsed: Option<Sitemap> =
                    if is_success(sub.fetch.status) { parse_sitemap(&sub.body).ok() } else { None };
                match parsed {
                    Some(m) => locs.extend(m.locs),
                    None => report.failing.push(SitemapFailure {
                        url: child.clone(),
                        status: sub.fetch.status,
                        error: "child sitemap could not be read".to_string(),
                    }),
                }
            }
            locs
        } else {
            top.locs
        };
        report.urls_listed = locs.len() as u64;
        for loc in locs {
            if report.urls_checked >= opts.max_sitemap_urls {
                break;
            }
            let known = results.get(&loc).cloned();
            if known.is_none() && !self.may_fetch(&loc) {
                referrers.push(&loc, url.clone());
                push_unique(blocked, loc);
                continue;
            }
            report.urls_checked += 1;
            let f = known.unwrap_or_else(|| self.fetch(&loc, true).fetch);
            if !is_success(f.status) {
                report.failing.push(SitemapFailure { url: loc.clone(), status: f.status, error: f.error.clone() });
            }
            results.insert(loc, f);
        }
        report
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fetch(status: u16, location: &str) -> Fetch {
        Fetch { status, location: location.to_string(), ..Fetch::default() }
    }

    #[test]
    fn broken_means_failed_4xx_5xx_or_a_redirect_to_nowhere() {
        assert!(is_broken(&fetch(0, "")));
        assert!(is_broken(&fetch(404, "")));
        assert!(is_broken(&fetch(503, "")));
        assert!(is_broken(&fetch(301, "")));
        assert!(!is_broken(&fetch(301, "https://example.com/new")));
        assert!(!is_broken(&fetch(200, "")));
        assert!(!is_broken(&fetch(204, "")));
        assert!(is_success(200) && is_success(299) && !is_success(199) && !is_success(300));
    }
}
