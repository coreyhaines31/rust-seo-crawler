//! Turns a [`Report`] into the text people read or the JSON other tools read.

use std::fmt::Write;

use crate::crawl::{is_broken, Fetch, Report};
use crate::robots::ROBOTS_AGENT;

/// The report as indented JSON, ending with a newline.
pub fn to_json(r: &Report) -> String {
    let mut out = serde_json::to_string_pretty(r).expect("a report always serializes");
    out.push('\n');
    out
}

/// The report as plain text: pages, duplicate titles, broken links, sitemap, robots.txt, then a
/// summary.
pub fn to_text(r: &Report) -> String {
    let mut s = String::new();
    // Writing to a String cannot fail.
    let _ = write_text(&mut s, r);
    s
}

fn write_text(s: &mut String, r: &Report) -> std::fmt::Result {
    writeln!(s, "SEO crawl of {}", r.start)?;
    write!(s, "Crawled {} page(s), limit {}.", r.pages.len(), r.max_pages)?;
    if r.not_crawled > 0 {
        write!(s, " {} more linked page(s) were not crawled; raise --max-pages to include them.", r.not_crawled)?;
    }
    s.push_str("\n\nPAGES\n");
    for p in &r.pages {
        write!(s, "  {}  {}", status_label(p.status), p.url)?;
        if !p.redirect_to.is_empty() {
            write!(s, " -> {}", p.redirect_to)?;
        }
        s.push('\n');
        if !p.error.is_empty() {
            writeln!(s, "       error: {}", p.error)?;
        }
        if p.is_html {
            writeln!(s, "       title: {}", or_missing(&p.title))?;
            writeln!(s, "       description: {}", or_missing(&p.description))?;
            if !p.canonical.is_empty() {
                writeln!(s, "       canonical: {}", p.canonical)?;
            }
            if p.missing_h1 {
                s.push_str("       h1: MISSING\n");
            }
        }
        if p.noindex {
            writeln!(s, "       noindex: via {}", p.noindex_via)?;
        }
    }

    writeln!(s, "\nDUPLICATE TITLES ({})", r.duplicate_titles.len())?;
    if r.duplicate_titles.is_empty() {
        s.push_str("  none\n");
    }
    for d in &r.duplicate_titles {
        writeln!(s, "  \"{}\" on {} pages", d.title, d.urls.len())?;
        for u in &d.urls {
            writeln!(s, "       {u}")?;
        }
    }

    writeln!(s, "\nBROKEN LINKS ({})", r.broken_links.len())?;
    if r.broken_links.is_empty() {
        s.push_str("  none\n");
    }
    for b in &r.broken_links {
        writeln!(s, "  {}  {}", status_label(b.status), b.url)?;
        if !b.error.is_empty() {
            writeln!(s, "       error: {}", b.error)?;
        }
        write_list(s, "linked from:", &b.found_on)?;
    }

    s.push_str("\nSITEMAP\n");
    let m = &r.sitemap;
    if m.found {
        writeln!(
            s,
            "  {}: {} URL(s) listed, {} checked, {} failing",
            m.url,
            m.urls_listed,
            m.urls_checked,
            m.failing.len()
        )?;
        for f in &m.failing {
            writeln!(s, "  {}  {}", status_label(f.status), f.url)?;
            if !f.error.is_empty() {
                writeln!(s, "       error: {}", f.error)?;
            }
        }
    } else if !m.error.is_empty() {
        writeln!(s, "  {}: could not be read: {}", m.url, m.error)?;
    } else {
        writeln!(s, "  none found at {}", m.url)?;
    }

    s.push_str("\nROBOTS.TXT\n");
    let rb = &r.robots;
    if rb.found {
        writeln!(s, "  {}: {} rule(s) apply to {ROBOTS_AGENT}", rb.url, rb.rules)?;
    } else if !rb.error.is_empty() {
        writeln!(s, "  {}: {}", rb.url, rb.error)?;
    } else {
        writeln!(s, "  none found at {}, so every path is allowed", rb.url)?;
    }
    writeln!(s, "  {} URL(s) not requested because robots.txt disallows them", r.blocked.len())?;
    for b in &r.blocked {
        writeln!(s, "  ---  {}", b.url)?;
        write_list(s, "found on:", &b.found_on)?;
    }

    let count = |f: fn(&crate::crawl::PageReport) -> bool| r.pages.iter().filter(|p| f(p)).count();
    s.push_str("\nSUMMARY\n");
    writeln!(s, "  pages crawled:        {}", r.pages.len())?;
    writeln!(s, "  missing title:        {}", count(|p| p.missing_title))?;
    writeln!(s, "  missing description:  {}", count(|p| p.missing_description))?;
    writeln!(s, "  missing h1:           {}", count(|p| p.missing_h1))?;
    writeln!(s, "  noindex pages:        {}", count(|p| p.noindex))?;
    writeln!(s, "  duplicate titles:     {}", r.duplicate_titles.len())?;
    writeln!(s, "  broken links:         {}", r.broken_links.len())?;
    writeln!(s, "  failing sitemap URLs: {}", m.failing.len())?;
    writeln!(s, "  robots.txt blocked:   {}", r.blocked.len())
}

/// `items` under a label, with later items lined up under the first.
fn write_list(s: &mut String, label: &str, items: &[String]) -> std::fmt::Result {
    for (k, item) in items.iter().enumerate() {
        let shown = if k == 0 { label.to_string() } else { " ".repeat(label.len()) };
        writeln!(s, "       {shown} {item}")?;
    }
    Ok(())
}

/// 0 when nothing is broken, 1 when there are broken links or failing sitemap URLs, or a crawled
/// page failed (which covers a start page that nothing links to).
pub fn exit_status(r: &Report) -> u8 {
    let page_failed = r
        .pages
        .iter()
        .any(|p| is_broken(&Fetch { status: p.status, error: p.error.clone(), location: p.redirect_to.clone() }));
    if page_failed || !r.broken_links.is_empty() || !r.sitemap.failing.is_empty() {
        1
    } else {
        0
    }
}

/// A three-character status column: the code, or `ERR` when no response arrived.
fn status_label(status: u16) -> String {
    if status == 0 {
        "ERR".to_string()
    } else {
        status.to_string()
    }
}

/// `value`, or `MISSING` when it is empty.
fn or_missing(value: &str) -> &str {
    if value.is_empty() {
        "MISSING"
    } else {
        value
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crawl::{
        BlockedUrl, BrokenLink, DuplicateTitle, PageReport, RobotsReport, SitemapFailure, SitemapReport,
    };

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    /// A small report with one of each kind of finding.
    fn sample() -> Report {
        Report {
            start: "https://example.com/".into(),
            max_pages: 2,
            pages: vec![
                PageReport {
                    url: "https://example.com/".into(),
                    status: 200,
                    is_html: true,
                    title: "Home".into(),
                    missing_description: true,
                    missing_h1: true,
                    noindex: true,
                    noindex_via: "robots meta".into(),
                    links: 3,
                    ..PageReport::default()
                },
                PageReport {
                    url: "https://example.com/old".into(),
                    status: 301,
                    redirect_to: "https://example.com/new".into(),
                    ..PageReport::default()
                },
            ],
            duplicate_titles: vec![DuplicateTitle {
                title: "Home".into(),
                urls: strings(&["https://example.com/", "https://example.com/home"]),
            }],
            broken_links: vec![BrokenLink {
                url: "https://partner.example/gone".into(),
                status: 0,
                error: "connection refused".into(),
                found_on: strings(&["https://example.com/", "https://example.com/old"]),
            }],
            not_crawled: 5,
            external_links: 1,
            sitemap: SitemapReport {
                url: "https://example.com/sitemap.xml".into(),
                found: true,
                status: 200,
                urls_listed: 2,
                urls_checked: 2,
                failing: vec![SitemapFailure {
                    url: "https://example.com/retired".into(),
                    status: 410,
                    ..Default::default()
                }],
                ..SitemapReport::default()
            },
            robots: RobotsReport {
                url: "https://example.com/robots.txt".into(),
                found: true,
                status: 200,
                rules: 2,
                ..RobotsReport::default()
            },
            blocked: vec![BlockedUrl {
                url: "https://example.com/admin".into(),
                found_on: strings(&["https://example.com/", "https://example.com/sitemap.xml"]),
            }],
        }
    }

    fn assert_has(text: &str, part: &str) {
        assert!(text.contains(part), "missing {part:?} in:\n{text}");
    }

    #[test]
    fn the_text_report_lists_pages_broken_links_the_sitemap_and_a_summary() {
        let text = to_text(&sample());
        assert!(text.starts_with("SEO crawl of https://example.com/\n"));
        assert_has(&text, "Crawled 2 page(s), limit 2. 5 more linked page(s) were not crawled");
        assert_has(&text, "  200  https://example.com/\n       title: Home\n       description: MISSING\n       h1: MISSING\n       noindex: via robots meta\n");
        assert_has(&text, "  301  https://example.com/old -> https://example.com/new\n");
        assert_has(&text, "  ERR  https://partner.example/gone\n       error: connection refused\n");
        assert_has(&text, "       linked from: https://example.com/\n                    https://example.com/old\n");
        assert_has(&text, "https://example.com/sitemap.xml: 2 URL(s) listed, 2 checked, 1 failing\n  410  https://example.com/retired\n");
        assert_has(&text, "  missing title:        0\n  missing description:  1\n  missing h1:           1\n  noindex pages:        1\n  duplicate titles:     1\n  broken links:         1\n");
    }

    #[test]
    fn the_text_report_lists_what_robots_txt_blocked_and_where_it_was_found() {
        let text = to_text(&sample());
        assert_has(&text, "ROBOTS.TXT\n  https://example.com/robots.txt: 2 rule(s) apply to rust-seo-crawler\n");
        assert_has(
            &text,
            "  1 URL(s) not requested because robots.txt disallows them\n  ---  https://example.com/admin\n",
        );
        assert_has(&text, "       found on: https://example.com/\n                 https://example.com/sitemap.xml\n");
        assert_has(&text, "  robots.txt blocked:   1\n");
    }

    #[test]
    fn the_text_report_lists_duplicate_titles_with_their_pages() {
        let text = to_text(&sample());
        assert_has(&text, "DUPLICATE TITLES (1)\n  \"Home\" on 2 pages\n       https://example.com/\n       https://example.com/home\n");
        assert_has(&text, "  duplicate titles:     1\n");
        let mut r = sample();
        r.duplicate_titles.clear();
        assert_has(&to_text(&r), "DUPLICATE TITLES (0)\n  none\n");

        let mut r = sample();
        r.blocked.clear();
        r.robots =
            RobotsReport { url: "https://example.com/robots.txt".into(), status: 404, ..RobotsReport::default() };
        assert_has(
            &to_text(&r),
            "  none found at https://example.com/robots.txt, so every path is allowed\n  0 URL(s) not requested",
        );
        r.robots.error = "robots.txt answered 503, so every path is treated as disallowed".into();
        assert_has(&to_text(&r), "  https://example.com/robots.txt: robots.txt answered 503");
    }

    #[test]
    fn a_site_without_a_sitemap_says_so() {
        let mut r = sample();
        r.sitemap =
            SitemapReport { url: "https://example.com/sitemap.xml".into(), status: 404, ..SitemapReport::default() };
        assert_has(&to_text(&r), "  none found at https://example.com/sitemap.xml\n");
        r.sitemap.error = "sitemap is not valid XML".into();
        assert_has(&to_text(&r), "could not be read: sitemap is not valid XML");
    }

    #[test]
    fn the_json_report_round_trips_every_finding() {
        let json = to_json(&sample());
        assert!(json.ends_with("}\n"));
        let back: Report = serde_json::from_str(&json).unwrap();
        assert_eq!(back, sample());
        // Field names are the report's contract with other tools.
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["pages"][0]["noindex_via"], "robots meta");
        assert_eq!(value["pages"][0]["missing_h1"], true);
        assert_eq!(value["broken_links"][0]["found_on"][1], "https://example.com/old");
        assert_eq!(value["sitemap"]["failing"][0]["status"], 410);
        assert_eq!(value["robots"]["rules"], 2);
        assert_eq!(value["duplicate_titles"][0]["urls"].as_array().unwrap().len(), 2);
        assert_eq!(value["blocked"][0]["url"], "https://example.com/admin");
        assert_eq!(value["not_crawled"], 5);
        assert_eq!(value["external_links"], 1);
    }

    #[test]
    fn the_exit_status_is_1_only_when_something_is_broken() {
        assert_eq!(exit_status(&sample()), 1);
        let mut clean = sample();
        clean.broken_links.clear();
        clean.sitemap.failing.clear();
        assert_eq!(exit_status(&clean), 0);
        let mut unreachable = clean.clone();
        unreachable.pages = vec![PageReport {
            url: "https://example.com/".into(),
            status: 0,
            error: "connection refused".into(),
            ..PageReport::default()
        }];
        assert_eq!(exit_status(&unreachable), 1);
        let mut dead_end = clean;
        dead_end.pages[1].redirect_to.clear();
        assert_eq!(exit_status(&dead_end), 1);
    }
}
