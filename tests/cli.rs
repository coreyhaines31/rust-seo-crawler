//! Runs the `seo_crawler` binary against the fixture site in `common` and checks its output and
//! exit status.

mod common;

use std::process::{Command, Output};

use common::Site;

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_seo_crawler")).args(args).output().expect("run seo_crawler")
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn a_site_with_broken_links_prints_the_text_report_and_exits_1() {
    let site = Site::start(true, 200);
    let out = run(&["--timeout-ms", "5000", &site.start_url()]);
    assert_eq!(out.status.code(), Some(1));
    let text = stdout(&out);
    assert!(text.starts_with(&format!("SEO crawl of {}\nCrawled 7 page(s), limit 100.\n", site.start_url())), "{text}");
    for part in [
        "\nPAGES\n",
        "\nDUPLICATE TITLES (1)\n  \"About us\" on 2 pages\n",
        "\nBROKEN LINKS (4)\n",
        "\nSITEMAP\n",
        "\nROBOTS.TXT\n",
        "  3 URL(s) not requested because robots.txt disallows them\n",
        "  failing sitemap URLs: 2\n",
    ] {
        assert!(text.contains(part), "missing {part:?} in:\n{text}");
    }
}

#[test]
fn json_prints_the_same_findings_for_other_tools() {
    let site = Site::start(true, 200);
    let out = run(&["--json", "--max-pages=2", &site.start_url()]);
    assert_eq!(out.status.code(), Some(1));
    let report: seo_crawler::Report = serde_json::from_str(&stdout(&out)).expect("valid JSON report");
    assert_eq!(report.pages.len(), 2);
    assert_eq!(report.max_pages, 2);
    assert_eq!(report.not_crawled, 4);
    assert!(report.robots.found);
}

#[test]
fn a_clean_crawl_exits_0() {
    let site = Site::start(false, 200);
    // A plain-text page with no links, on a site without a sitemap.
    let start = format!("http://localhost:{}/ext-ok", site.port);
    let out = run(&["--no-external", &start]);
    assert_eq!(out.status.code(), Some(0), "{}", stdout(&out));
    assert!(stdout(&out).contains("  broken links:         0\n"));
}

#[test]
fn an_unreachable_start_page_exits_1() {
    let start = format!("http://127.0.0.1:{}/", common::dead_port());
    let out = run(&["--timeout-ms", "2000", &start]);
    assert_eq!(out.status.code(), Some(1));
    assert!(stdout(&out).contains("  ERR  "), "{}", stdout(&out));
}

#[test]
fn bad_arguments_exit_2_with_a_reason() {
    for args in [
        &[][..],
        &["--max-pages", "0", "https://example.com/"][..],
        &["--max-pages", "many", "https://example.com/"][..],
        &["--frobnicate", "https://example.com/"][..],
        &["ftp://example.com/"][..],
    ] {
        let out = run(args);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(out.stdout.is_empty(), "{args:?}");
        assert!(String::from_utf8_lossy(&out.stderr).starts_with("seo_crawler: "), "{args:?}");
    }
}

#[test]
fn help_and_version_exit_0() {
    let help = run(&["--help"]);
    assert_eq!(help.status.code(), Some(0));
    assert!(stdout(&help).contains("Usage: seo_crawler [OPTIONS] <URL>"));
    assert!(stdout(&help).contains("--max-sitemap-urls <N>"));
    let version = run(&["--version"]);
    assert_eq!(version.status.code(), Some(0));
    assert_eq!(stdout(&version), format!("seo_crawler {}\n", env!("CARGO_PKG_VERSION")));
}
