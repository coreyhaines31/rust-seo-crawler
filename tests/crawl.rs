//! End-to-end crawls of the fixture site in `common`, served on a loopback port.

mod common;

use common::{broken_at, crawl_site, page_at, paths};
use seo_crawler::host_of;

#[test]
fn a_crawl_reports_every_pages_seo_fields_and_status() {
    let r = crawl_site(true, 200, 100);
    // Breadth-first from the home page; the fragment link collapses into /about.
    let crawled: Vec<&str> = r.pages.iter().map(|p| p.url.as_str()).collect();
    assert_eq!(paths(&crawled), ["/", "/about", "/missing", "/error", "/old", "/bare", "/deep"]);
    assert_eq!(r.not_crawled, 0);

    let home = page_at(&r, "/");
    assert!(home.status == 200 && home.is_html);
    assert_eq!(home.title, "Home");
    assert_eq!(home.description, "The home page");
    assert!(host_of(&home.canonical).starts_with("localhost") && !home.missing_title && !home.missing_description);
    // About, missing, error, old, three partner links, bare, private and down. Mail and #top are
    // not links to check.
    assert_eq!(home.links, 10);

    let about = page_at(&r, "/about");
    assert!(about.title == "About us" && !about.missing_title && about.missing_description);

    let bare = page_at(&r, "/bare");
    assert!(bare.missing_title && bare.missing_description && bare.canonical.is_empty());

    let old = page_at(&r, "/old");
    assert!(old.status == 301 && old.redirect_to.ends_with("/about") && !old.is_html);
    assert!(!old.missing_title);

    assert_eq!(page_at(&r, "/missing").status, 404);
    assert_eq!(page_at(&r, "/error").status, 500);
    assert_eq!(r.external_links, 4);
}

#[test]
fn pages_without_an_h1_and_pages_marked_noindex_are_flagged() {
    let r = crawl_site(false, 200, 100);
    assert!(!page_at(&r, "/").missing_h1 && !page_at(&r, "/deep").missing_h1);
    assert!(page_at(&r, "/about").missing_h1 && page_at(&r, "/bare").missing_h1);
    // Only successful HTML pages are checked for an h1.
    assert!(!page_at(&r, "/missing").missing_h1 && !page_at(&r, "/old").missing_h1);

    assert!(!page_at(&r, "/").noindex);
    // A header for another crawler does not count.
    assert!(!page_at(&r, "/about").noindex);
    let bare = page_at(&r, "/bare");
    assert!(bare.noindex);
    assert_eq!(bare.noindex_via, "X-Robots-Tag");
    let deep = page_at(&r, "/deep");
    assert!(deep.noindex);
    assert_eq!(deep.noindex_via, "robots meta and X-Robots-Tag");
    // A failed page is not indexable anyway, so its header is not reported.
    assert!(!page_at(&r, "/error").noindex);
}

#[test]
fn titles_shared_by_several_pages_are_listed_once_with_every_page() {
    let r = crawl_site(false, 200, 100);
    // Home is unique, and /bare has no title, so neither is a duplicate.
    assert_eq!(r.duplicate_titles.len(), 1);
    assert_eq!(r.duplicate_titles[0].title, "About us");
    assert_eq!(paths(&r.duplicate_titles[0].urls), ["/about", "/deep"]);
}

#[test]
fn broken_links_name_the_pages_that_link_to_them() {
    let r = crawl_site(true, 200, 100);
    assert_eq!(r.broken_links.len(), 4, "{:#?}", r.broken_links);

    let missing = broken_at(&r, "/missing").expect("/missing is broken");
    assert_eq!(missing.status, 404);
    assert_eq!(paths(&missing.found_on), ["/", "/about"]);

    let error = broken_at(&r, "/error").expect("/error is broken");
    assert_eq!(error.status, 500);
    assert_eq!(paths(&error.found_on), ["/"]);

    let gone = broken_at(&r, "/ext-gone").expect("/ext-gone is broken");
    assert!(gone.status == 404 && host_of(&gone.url).starts_with("127.0.0.1"));

    // A host whose robots.txt cannot be reached is broken, with no request for the link itself.
    let down = broken_at(&r, "/down").expect("/down is broken");
    assert_eq!(down.status, 0);
    assert!(down.error.starts_with("robots.txt could not be fetched: "), "{}", down.error);

    // A redirect with a target is followed, and a working external link is not broken.
    assert!(broken_at(&r, "/old").is_none());
    assert!(broken_at(&r, "/ext-ok").is_none());
}

#[test]
fn the_sitemap_is_read_and_its_failing_urls_are_listed() {
    let r = crawl_site(true, 200, 100);
    assert!(r.sitemap.found && r.sitemap.status == 200 && r.sitemap.error.is_empty());
    // /private/listed is disallowed, so it is listed but not checked.
    assert_eq!((r.sitemap.urls_listed, r.sitemap.urls_checked), (5, 4));
    let failing: Vec<&str> = r.sitemap.failing.iter().map(|f| f.url.as_str()).collect();
    assert_eq!(paths(&failing), ["/retired", "/old"]);
    let statuses: Vec<u16> = r.sitemap.failing.iter().map(|f| f.status).collect();
    assert_eq!(statuses, [404, 301]);

    let without = crawl_site(false, 200, 100);
    assert!(!without.sitemap.found && without.sitemap.status == 404 && without.sitemap.error.is_empty());
    assert!(without.sitemap.failing.is_empty());
}

#[test]
fn the_page_limit_stops_the_crawl_and_counts_what_was_left() {
    let r = crawl_site(false, 200, 2);
    let crawled: Vec<&str> = r.pages.iter().map(|p| p.url.as_str()).collect();
    assert_eq!(paths(&crawled), ["/", "/about"]);
    // Queued from the home page but never fetched: /missing, /error, /old and /bare.
    assert_eq!(r.not_crawled, 4);
    // Unfetched pages are not reported as broken; the external link was still checked.
    assert!(broken_at(&r, "/missing").is_none());
    assert!(broken_at(&r, "/ext-gone").is_some());
}

#[test]
fn robots_txt_keeps_the_crawler_away_from_disallowed_urls_and_reports_them() {
    let r = crawl_site(true, 200, 100);
    assert!(r.robots.found && r.robots.status == 200 && r.robots.rules == 1 && r.robots.error.is_empty());
    assert_eq!(paths(&[&r.robots.url]), ["/robots.txt"]);
    // The crawler's own group applies, so /about (blocked only for *) is crawled.
    assert_eq!(page_at(&r, "/about").status, 200);
    // Blocked on this host, on the partner host (its own robots.txt), and in the sitemap.
    let blocked: Vec<&str> = r.blocked.iter().map(|b| b.url.as_str()).collect();
    assert_eq!(paths(&blocked), ["/private/report", "/private/partner", "/private/listed"]);
    assert!(host_of(&r.blocked[1].url).starts_with("127.0.0.1"));
    assert_eq!(paths(&r.blocked[0].found_on), ["/"]);
    assert_eq!(paths(&r.blocked[2].found_on), ["/sitemap.xml"]);
    // Never requested, so never reported as crawled or broken.
    assert!(r.pages.iter().all(|p| !p.url.contains("/private/")));
    assert!(broken_at(&r, "/private/report").is_none() && broken_at(&r, "/private/partner").is_none());
}

#[test]
fn robots_txt_that_answers_404_allows_everything_and_503_allows_nothing() {
    let open = crawl_site(false, 404, 100);
    assert!(!open.robots.found && open.robots.status == 404 && open.robots.error.is_empty());
    assert!(open.blocked.is_empty());
    assert_eq!(page_at(&open, "/private/report").status, 404);

    let closed = crawl_site(true, 503, 100);
    assert_eq!(closed.robots.status, 503);
    assert!(closed.robots.error.contains("every path is treated as disallowed"));
    assert!(closed.pages.is_empty() && closed.not_crawled == 0);
    let blocked: Vec<&str> = closed.blocked.iter().map(|b| b.url.as_str()).collect();
    assert_eq!(paths(&blocked), ["/", "/sitemap.xml"]);
    assert_eq!(closed.sitemap.error, "robots.txt disallows the sitemap");
}

#[test]
fn turning_off_external_checks_still_counts_external_links() {
    let site = common::Site::start(false, 200);
    let r = seo_crawler::crawl(&seo_crawler::Options {
        start: site.start_url(),
        check_external: false,
        timeout_ms: 5_000,
        ..seo_crawler::Options::default()
    });
    assert_eq!(r.external_links, 4);
    assert!(broken_at(&r, "/ext-gone").is_none() && broken_at(&r, "/down").is_none());
    // Only the start host's robots.txt was read, so nothing on the partner host is blocked.
    assert!(r.blocked.iter().all(|b| host_of(&b.url).starts_with("localhost")));
}
