//! A small fixture site served by a real HTTP server on a loopback port, for end-to-end crawls.
//!
//! The crawl starts at `http://localhost:PORT/`. Links to `http://127.0.0.1:PORT/` point at the
//! same server but count as another host, so external-link checks never leave the machine.

#![allow(dead_code)]

use std::io::{BufRead, BufReader, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};

use seo_crawler::{crawl, BrokenLink, Options, PageReport, Report};

/// The fixture site, listening until it is dropped.
pub struct Site {
    pub port: u16,
    stop: Arc<AtomicBool>,
    accept: Option<JoinHandle<()>>,
}

/// What the fixture serves. `sitemap` is whether it serves `/sitemap.xml`; `robots` is the status
/// `/robots.txt` answers with (200 serves rules).
#[derive(Clone, Copy)]
struct Config {
    port: u16,
    sitemap: bool,
    robots: u16,
    dead_port: u16,
}

impl Site {
    pub fn start(sitemap: bool, robots: u16) -> Site {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind a loopback port");
        let port = listener.local_addr().unwrap().port();
        let config = Config { port, sitemap, robots, dead_port: dead_port() };
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = Arc::clone(&stop);
        let accept = thread::spawn(move || {
            for stream in listener.incoming() {
                if stopping.load(Ordering::Acquire) {
                    break;
                }
                if let Ok(stream) = stream {
                    thread::spawn(move || serve(stream, config));
                }
            }
        });
        Site { port, stop, accept: Some(accept) }
    }

    /// The URL the crawl starts from.
    pub fn start_url(&self) -> String {
        format!("http://localhost:{}/", self.port)
    }
}

impl Drop for Site {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        // Wake the accept loop so it sees the flag.
        let _ = TcpStream::connect(("127.0.0.1", self.port));
        if let Some(accept) = self.accept.take() {
            let _ = accept.join();
        }
    }
}

/// A port that was free a moment ago and has nothing listening on it now.
pub fn dead_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind a loopback port");
    listener.local_addr().unwrap().port()
}

/// Answers one request and closes the connection.
fn serve(stream: TcpStream, config: Config) {
    let mut reader = BufReader::new(&stream);
    let mut request_line = String::new();
    if reader.read_line(&mut request_line).is_err() {
        return;
    }
    loop {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) if line == "\r\n" || line == "\n" => break,
            Ok(_) => {}
        }
    }
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("/");
    let path = target.split('?').next().unwrap_or("/");
    let answer = if method == "GET" || method == "HEAD" {
        route(path, config)
    } else {
        Answer::text(405, "method not allowed")
    };
    let mut out = format!("HTTP/1.1 {} Fixture\r\nconnection: close\r\ncontent-length: {}\r\n", answer.status, answer.body.len());
    for (name, value) in &answer.headers {
        out.push_str(&format!("{name}: {value}\r\n"));
    }
    out.push_str("\r\n");
    let mut writer = &stream;
    let _ = writer.write_all(out.as_bytes());
    if method != "HEAD" {
        let _ = writer.write_all(answer.body.as_bytes());
    }
    let _ = writer.flush();
    let _ = stream.shutdown(Shutdown::Write);
}

struct Answer {
    status: u16,
    headers: Vec<(&'static str, String)>,
    body: String,
}

impl Answer {
    fn text(status: u16, body: &str) -> Answer {
        Answer { status, headers: vec![("content-type", "text/plain; charset=utf-8".into())], body: body.into() }
    }

    /// A 200 HTML response.
    fn page(body: String) -> Answer {
        Answer { status: 200, headers: vec![("content-type", "text/html; charset=utf-8".into())], body }
    }

    fn header(mut self, name: &'static str, value: &str) -> Answer {
        self.headers.push((name, value.into()));
        self
    }
}

fn route(path: &str, c: Config) -> Answer {
    let port = c.port;
    let other_host = format!("http://127.0.0.1:{port}");
    let dead_port = c.dead_port;
    match path {
        "/" => Answer::page(format!(
            r##"<html><head><title>Home</title>
<meta name="description" content="The home page">
<link rel="canonical" href="http://localhost:{port}/">
</head><body><h1>Welcome</h1>
<a href="/about">About</a> <a href="/about#team">Team</a>
<a href="/missing">Missing</a> <a href="/error">Error</a> <a href="/old">Old</a>
<a href="{other_host}/ext-ok">Partner</a> <a href="{other_host}/ext-gone">Gone partner</a>
<a href="mailto:hi@example.com">Mail</a> <a href="#top">Top</a>
<a href="bare">Bare</a>
<a href="/private/report">Private</a> <a href="{other_host}/private/partner">Private partner</a>
<a href="http://127.0.0.1:{dead_port}/down">Down</a>
</body></html>"##
        )),
        "/about" => Answer::page(
            r#"<html><head><title>About us</title></head>
<body><a href="/">Home</a> <a href="missing">Missing again</a></body></html>"#
                .to_string(),
        )
        .header("x-robots-tag", "googlebot: noindex"),
        "/bare" => Answer::page(r#"<html><body><p>No head at all.</p><a href="/deep">Deeper</a></body></html>"#.to_string())
            .header("x-robots-tag", "rust-seo-crawler: noindex"),
        "/old" => Answer { status: 301, headers: vec![("location", "/about".into())], body: String::new() },
        "/error" => Answer::text(500, "boom").header("x-robots-tag", "noindex"),
        "/ext-ok" => Answer::text(200, "partner"),
        "/sitemap.xml" if c.sitemap => Answer {
            status: 200,
            headers: vec![("content-type", "application/xml".into())],
            body: format!(
                r#"<?xml version="1.0" encoding="UTF-8"?>
<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">
  <url><loc>http://localhost:{port}/</loc></url>
  <url><loc>http://localhost:{port}/about</loc></url>
  <url><loc>http://localhost:{port}/retired</loc></url>
  <url><loc>http://localhost:{port}/old</loc></url>
  <url><loc>http://localhost:{port}/private/listed</loc></url>
</urlset>
"#
            ),
        },
        "/sitemap.xml" => Answer::text(404, "no sitemap"),
        // The * group would block /about, but the crawler has its own group.
        "/robots.txt" if c.robots == 200 => Answer::text(
            200,
            "User-agent: *\nDisallow: /about\n\nUser-agent: rust-seo-crawler\nDisallow: /private/\n",
        ),
        "/robots.txt" => Answer::text(c.robots, "no robots.txt"),
        "/deep" => Answer::page(
            "<title>About us</title><meta name=description content=Deep><meta name=robots content=noindex><h1>Deep</h1>"
                .to_string(),
        )
        .header("x-robots-tag", "noindex"),
        _ => Answer::text(404, "not found"),
    }
}

/// Serves the fixture site on a fresh loopback port, crawls it with `max_pages`, and stops the
/// server.
pub fn crawl_site(sitemap: bool, robots: u16, max_pages: u64) -> Report {
    let site = Site::start(sitemap, robots);
    crawl(&Options { start: site.start_url(), max_pages, timeout_ms: 5_000, ..Options::default() })
}

/// The path of an absolute URL.
pub fn path(url: &str) -> String {
    url::Url::parse(url).map(|u| u.path().to_string()).unwrap_or_default()
}

/// Every URL in `urls` with its scheme and host removed.
pub fn paths<S: AsRef<str>>(urls: &[S]) -> Vec<String> {
    urls.iter().map(|u| path(u.as_ref())).collect()
}

/// The page with `path` on the fixture host, which must exist.
pub fn page_at<'a>(r: &'a Report, wanted: &str) -> &'a PageReport {
    r.pages.iter().find(|p| path(&p.url) == wanted).unwrap_or_else(|| panic!("no page {wanted} in {:#?}", r.pages))
}

/// The broken link whose URL ends with `suffix`, if one was reported.
pub fn broken_at<'a>(r: &'a Report, suffix: &str) -> Option<&'a BrokenLink> {
    r.broken_links.iter().find(|b| b.url.ends_with(suffix))
}
