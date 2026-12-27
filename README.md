# rust-seo-crawler

One small binary that crawls a website and reports the SEO basics.

This is the Rust version of [blood-seo-crawler](https://github.com/coreyhaines31/blood-seo-crawler). It has the same checks, options, report formats and exit status. There is also a Go version, [`go-seo-crawler`](https://github.com/coreyhaines31/go-seo-crawler).

Give it a starting URL. It crawls the pages on that host, following `robots.txt`, and reports:

- each page's status code, title, meta description and canonical URL, and whether the title, description or `<h1>` is missing
- pages marked `noindex`, by a robots meta tag or an `X-Robots-Tag` header
- titles that more than one page uses
- broken links (4xx, 5xx, or requests that failed) and the pages that link to them, including links to other hosts
- whether `/sitemap.xml` exists, and which URLs listed in it do not answer 2xx
- URLs it did not request because `robots.txt` disallows them, and where it found them

It prints a readable report, or JSON with `--json`. It has no accounts, no hosted service, no analytics and no tracking. It only sends requests to the site you point it at and the links that site makes.

## Build

You need Rust 1.85 or newer ([rustup](https://rustup.rs) installs it) and a C compiler, which the TLS library uses at build time.

```sh
git clone https://github.com/coreyhaines31/rust-seo-crawler
cd rust-seo-crawler
cargo build --release
```

The binary is `target/release/seo_crawler`. `cargo install --path .` puts it on your `PATH` instead.

## Run

```sh
seo_crawler https://example.com/
seo_crawler --max-pages 500 https://example.com/
seo_crawler --json example.com > report.json
seo_crawler --no-external --timeout-ms 3000 http://localhost:3000/
```

| Option | Default | What it does |
|---|---|---|
| `<URL>` | | Where to start. Without a scheme, `https://` is assumed. Only pages on this host (and port) are crawled. |
| `--max-pages N` | 100 | Stop after fetching this many pages on the host. |
| `--json` | off | Print the report as JSON instead of text. |
| `--no-external` | off | Do not request links to other hosts. |
| `--max-sitemap-urls N` | 500 | Check at most this many URLs from the sitemap. |
| `--timeout-ms N` | 10000 | Time limit for each phase of a request (connect, headers, body). A whole request gets three times this. |
| `-h`, `--help` | | Print help. |
| `-V`, `--version` | | Print the version. |

Options take their value as the next argument or after `=`, as in `--max-pages=500`.

The exit status is 0 when nothing is broken, 1 when a crawled page, a link or a sitemap URL fails, and 2 for bad arguments, so the crawler can gate a CI job.

A text report looks like this:

```text
SEO crawl of http://localhost:8765/
Crawled 4 page(s), limit 100.

PAGES
  200  http://localhost:8765/
       title: Demo site
       description: A demo
  200  http://localhost:8765/about.html
       title: About
       description: MISSING
       h1: MISSING
       noindex: via robots meta
  200  http://localhost:8765/team.html
       title: About
       description: The team
  404  http://localhost:8765/nope.html

DUPLICATE TITLES (1)
  "About" on 2 pages
       http://localhost:8765/about.html
       http://localhost:8765/team.html

BROKEN LINKS (2)
  404  http://localhost:8765/nope.html
       linked from: http://localhost:8765/
  ERR  http://127.0.0.1:9/
       error: robots.txt could not be fetched: GET http://127.0.0.1:9/robots.txt: io: Connection refused (os error 111)
       linked from: http://localhost:8765/

SITEMAP
  http://localhost:8765/sitemap.xml: 3 URL(s) listed, 3 checked, 1 failing
  404  http://localhost:8765/gone.html

ROBOTS.TXT
  http://localhost:8765/robots.txt: 1 rule(s) apply to rust-seo-crawler
  1 URL(s) not requested because robots.txt disallows them
  ---  http://localhost:8765/private/plans.html
       found on: http://localhost:8765/

SUMMARY
  pages crawled:        4
  missing title:        0
  missing description:  1
  missing h1:           1
  noindex pages:        1
  duplicate titles:     1
  broken links:         2
  failing sitemap URLs: 1
  robots.txt blocked:   1
```

The JSON report has the same content: `pages` (each with `missing_h1`, `noindex` and `noindex_via`), `duplicate_titles`, `broken_links` (each with `found_on`), `not_crawled`, `external_links`, `sitemap`, `robots` and `blocked` (each with `found_on`). Its field names match blood-seo-crawler's. Missing h1s, noindex pages, duplicate titles and blocked URLs are reported but do not change the exit status.

## How it decides

- **Same host** means the same host name and port. `http://` and `https://` on the same host count as one site; `www.example.com` and `example.com` do not.
- **Pages are crawled breadth-first**, one request at a time, starting from the URL you give. `#fragments` are dropped, and `mailto:`, `tel:` and `javascript:` links are skipped.
- **Redirects are followed, not reported as broken.** A page that answers 301 is listed with its target, and the target is crawled or checked like any other link. A redirect with no `Location` is broken.
- **Links to other hosts** are checked with `HEAD`, falling back to `GET` when the server refuses `HEAD`.
- **Sitemap URLs must answer 2xx.** A sitemap URL that redirects is listed as failing, because sitemaps should list final URLs. A sitemap index is followed one level down (up to 20 child sitemaps).
- **Pages over 5 MiB** and requests that time out are reported as failed.
- **Plain HTTP and private addresses are allowed**, so you can crawl `localhost` and staging servers. Proxy environment variables such as `HTTPS_PROXY` are ignored; requests go straight to each host.
- **`robots.txt` is read for every host before anything else on it is requested**, following [RFC 9309](https://www.rfc-editor.org/rfc/rfc9309). The crawler's name there is `rust-seo-crawler`: a group naming it wins over `User-agent: *`, the longest matching `Allow` or `Disallow` decides (`Allow` wins a tie), and `*` and `$` work. Disallowed pages, links to other hosts and sitemap URLs are never requested. A `robots.txt` that answers 4xx allows everything; one that answers 5xx disallows everything. When `robots.txt` gets no response at all, links to that host are reported as broken without being requested.
- **A missing h1** means a successful HTML page with no `<h1>` element.
- **Noindex** means a successful page whose `<meta name="robots">` (or `<meta name="rust-seo-crawler">`) or `X-Robots-Tag` header says `noindex` or `none`. An `X-Robots-Tag` such as `googlebot: noindex`, naming another crawler, does not count.
- **Duplicate titles** are exact matches, after whitespace is collapsed, between successful HTML pages.

Requests carry the user agent `rust-seo-crawler/0.1 (+https://github.com/coreyhaines31/rust-seo-crawler)`, so site owners can recognize the crawler in their logs.

## Limits of v1

- It does not run JavaScript, so links that a page adds with scripts are not seen.
- Links are read from `<a href>` only. Images, scripts, stylesheets, `<link rel="alternate">` and `<base href>` are not checked or used.
- HTML is read by a tag scanner, not a full HTML parser. It handles comments, `<script>`, `<style>`, quoted and unquoted attributes and truncated markup, but not every browser error-recovery rule.
- Character references in titles, descriptions and links are decoded when they are numeric (`&#233;`, `&#xE9;`) or one of the common named entities (`&amp;`, `&lt;`, `&gt;`, `&quot;`, `&apos;`, `&nbsp;`, typographic quotes and dashes, and a few symbols). Other named entities are left as written.
- Pages are fetched one at a time, with no delay between requests and no `Crawl-delay` support.
- Only `/sitemap.xml` is read. `Sitemap:` lines in `robots.txt` and gzipped sitemaps are not.
- Response bodies are read as UTF-8; pages in other encodings may show replacement characters in titles and descriptions.

## Dependencies

| Crate | Why |
|---|---|
| [`ureq`](https://crates.io/crates/ureq) | HTTP/1.1 client, with [`rustls`](https://crates.io/crates/rustls) for TLS and the Mozilla root certificates from [`webpki-roots`](https://crates.io/crates/webpki-roots) |
| [`url`](https://crates.io/crates/url) | Parsing and resolving URLs the way browsers do |
| [`quick-xml`](https://crates.io/crates/quick-xml) | Reading sitemap XML |
| [`serde`](https://crates.io/crates/serde) and [`serde_json`](https://crates.io/crates/serde_json) | The JSON report |

Argument parsing, HTML scanning and `robots.txt` matching use only the standard library. `Cargo.lock` is committed, and `resolver = "3"` keeps dependency updates on versions that build with Rust 1.85.

## Test

```sh
cargo test
```

The crawl tests start a real HTTP server on a loopback port (`127.0.0.1:0`), serve a small fixture site (good pages, a missing page, a 500, a redirect, noindex pages, a duplicate title, a sitemap and a `robots.txt`), and crawl it. The command-line tests run the built binary against the same site and check its output and exit status. They never touch the public internet. Unit tests next to each module cover HTML extraction, `robots.txt` rules, URL resolution, sitemap parsing, the report formats and argument parsing.

Before a commit, also run:

```sh
cargo clippy --all-targets
cargo build --release
```

GitHub Actions runs all three on every push and pull request.

## Layout

| File | What it holds |
|---|---|
| `src/main.rs` | Command-line arguments and the program entry |
| `src/crawl.rs` | The crawl, link checks, sitemap checks and HTTP requests |
| `src/extract.rs` | Reading title, description, canonical, h1, robots meta and links from HTML |
| `src/robots.rs` | Reading `robots.txt` rules and `noindex` directives |
| `src/sitemap.rs` | Reading `<loc>` values from sitemap XML |
| `src/urls.rs` | Resolving links and comparing hosts |
| `src/report.rs` | The text and JSON reports and the exit status |
| `tests/common/mod.rs` | The loopback fixture site |
| `tests/crawl.rs`, `tests/cli.rs` | End-to-end crawls and command-line runs |

## License

MIT. See [LICENSE](LICENSE).

## Related

This crawler reports SEO problems. For help acting on them, [Marketing Skills](https://marketing-skills.com) by Corey Haines includes SEO skills for agents. [Magister](https://magistermarketing.com/) is a marketing agent platform that gives AI agents marketing context and tools.

## Other Rust primitives

Other small open-source tools in the same set of Rust primitives:

- [rust-analytics](https://github.com/coreyhaines31/rust-analytics): a small self-hosted collector for pageviews and custom events
- [rust-forms](https://github.com/coreyhaines31/rust-forms): a single-binary endpoint that stores HTML form submissions
- [rust-links](https://github.com/coreyhaines31/rust-links): a short-link and UTM redirector with click reports
- [rust-email-verifier](https://github.com/coreyhaines31/rust-email-verifier): checks whether an email address can receive mail
- [rust-sitemap](https://github.com/coreyhaines31/rust-sitemap): checks sitemaps and robots.txt, and generates sitemaps
- [rust-structured-data](https://github.com/coreyhaines31/rust-structured-data): checks a page's JSON-LD structured data
- [rust-og-image](https://github.com/coreyhaines31/rust-og-image): writes 1200x630 Open Graph PNG images
- [rust-link-preview](https://github.com/coreyhaines31/rust-link-preview): reads a page's title, description, and Open Graph and Twitter tags
- [rust-uptime](https://github.com/coreyhaines31/rust-uptime): checks a site's status, response time, and TLS certificate expiry
- [rust-webhooks](https://github.com/coreyhaines31/rust-webhooks): stores incoming webhooks and forwards them with retries
- [rust-invoice](https://github.com/coreyhaines31/rust-invoice): renders an invoice PDF from JSON
- [rust-email-auth](https://github.com/coreyhaines31/rust-email-auth): checks a domain's SPF, DMARC, and DKIM records
- [rust-llms-txt](https://github.com/coreyhaines31/rust-llms-txt): checks that a site's llms.txt exists and has the usual shape
