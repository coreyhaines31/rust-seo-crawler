//! The `seo_crawler` command: parse arguments, crawl, print the report.

use std::io::Write;
use std::process::ExitCode;

use seo_crawler::{crawl, exit_status, resolve_link, to_json, to_text, Options};

const VERSION: &str = env!("CARGO_PKG_VERSION");

const HELP: &str = "\
Crawl one website, respecting robots.txt, and report titles, descriptions, canonicals, h1s,
noindex pages, broken links and sitemap problems.

Usage: seo_crawler [OPTIONS] <URL>

Arguments:
  <URL>  Where to start, such as https://example.com/. Only pages on this host are crawled.

Options:
      --max-pages <N>         Stop after fetching this many pages [default: 100]
      --json                  Print the report as JSON
      --no-external           Do not request links to other hosts
      --max-sitemap-urls <N>  Check at most this many sitemap URLs [default: 500]
      --timeout-ms <N>        Time limit for each phase of a request, in milliseconds [default: 10000]
  -h, --help                  Print help
  -V, --version               Print version

Exit status: 0 when nothing is broken, 1 when links or sitemap URLs fail, 2 for bad arguments.
";

/// The command-line arguments.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Args {
    url: String,
    max_pages: u64,
    json: bool,
    no_external: bool,
    max_sitemap_urls: u64,
    timeout_ms: u64,
}

/// What the command line asks for.
#[derive(Debug, PartialEq, Eq)]
enum Command {
    Crawl(Args),
    Help,
    Version,
}

/// Reads the arguments after the program name. Options take their value as the next argument or
/// after `=`, and `--` ends the options.
fn parse_args<S: AsRef<str>>(argv: &[S]) -> Result<Command, String> {
    let mut url: Option<String> = None;
    let mut args = Args {
        url: String::new(),
        max_pages: 100,
        json: false,
        no_external: false,
        max_sitemap_urls: 500,
        timeout_ms: 10_000,
    };
    let mut rest = argv.iter().map(AsRef::as_ref);
    let mut options_done = false;
    while let Some(arg) = rest.next() {
        if options_done || !arg.starts_with('-') || arg == "-" {
            if url.is_some() {
                return Err(format!("unexpected argument '{arg}'"));
            }
            url = Some(arg.to_string());
            continue;
        }
        let (name, inline) = match arg.split_once('=') {
            Some((name, value)) => (name, Some(value)),
            None => (arg, None),
        };
        let flag = |set: &mut bool| -> Result<(), String> {
            match inline {
                Some(_) => Err(format!("{name} does not take a value")),
                None => {
                    *set = true;
                    Ok(())
                }
            }
        };
        match name {
            "--" if inline.is_none() => options_done = true,
            "-h" | "--help" => return Ok(Command::Help),
            "-V" | "--version" => return Ok(Command::Version),
            "--json" => flag(&mut args.json)?,
            "--no-external" => flag(&mut args.no_external)?,
            "--max-pages" | "--max-sitemap-urls" | "--timeout-ms" => {
                let value = match inline {
                    Some(v) => v,
                    None => rest.next().ok_or_else(|| format!("{name} needs a value"))?,
                };
                let n: u64 =
                    value.parse().map_err(|_| format!("{name} needs a whole number, not '{value}'"))?;
                match name {
                    "--max-pages" => args.max_pages = n,
                    "--max-sitemap-urls" => args.max_sitemap_urls = n,
                    _ => args.timeout_ms = n,
                }
            }
            _ => return Err(format!("unknown option '{name}'")),
        }
    }
    args.url = url.ok_or("missing the <URL> to crawl")?;
    Ok(Command::Crawl(args))
}

/// The crawl options for `args`, or why they are unusable. A URL without a scheme gets `https://`.
fn options_from(args: &Args) -> Result<Options, String> {
    let raw = args.url.trim();
    let url = if raw.contains("://") { raw.to_string() } else { format!("https://{raw}") };
    let start = resolve_link(&url, &url).ok_or_else(|| format!("not an http or https URL: {}", args.url))?;
    if args.max_pages == 0 {
        return Err("--max-pages must be at least 1".to_string());
    }
    Ok(Options {
        start,
        max_pages: args.max_pages,
        check_external: !args.no_external,
        max_sitemap_urls: args.max_sitemap_urls,
        timeout_ms: args.timeout_ms,
    })
}

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let args = match parse_args(&argv) {
        Ok(Command::Crawl(args)) => args,
        Ok(Command::Help) => {
            print!("{HELP}");
            return ExitCode::SUCCESS;
        }
        Ok(Command::Version) => {
            println!("seo_crawler {VERSION}");
            return ExitCode::SUCCESS;
        }
        Err(why) => {
            eprintln!("seo_crawler: {why}\n\nRun 'seo_crawler --help' for usage.");
            return ExitCode::from(2);
        }
    };
    let opts = match options_from(&args) {
        Ok(opts) => opts,
        Err(why) => {
            eprintln!("seo_crawler: {why}");
            return ExitCode::from(2);
        }
    };
    // The person running the crawler picks the site, so plain HTTP and private addresses
    // (staging servers, localhost) are allowed.
    let report = crawl(&opts);
    let out = if args.json { to_json(&report) } else { to_text(&report) };
    let mut stdout = std::io::stdout().lock();
    if stdout.write_all(out.as_bytes()).and_then(|()| stdout.flush()).is_err() {
        return ExitCode::from(1);
    }
    ExitCode::from(exit_status(&report))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn crawl_args(argv: &[&str]) -> Args {
        match parse_args(argv) {
            Ok(Command::Crawl(args)) => args,
            other => panic!("expected crawl arguments, got {other:?}"),
        }
    }

    #[test]
    fn arguments_become_crawl_options() {
        let args = crawl_args(&["--max-pages", "7", "--no-external", "--json", "example.com/blog#x"]);
        assert!(args.json);
        let opts = options_from(&args).unwrap();
        assert_eq!(opts.start, "https://example.com/blog");
        assert_eq!(opts.max_pages, 7);
        assert!(!opts.check_external);
        assert_eq!((opts.max_sitemap_urls, opts.timeout_ms), (500, 10_000));

        let args = crawl_args(&["--max-sitemap-urls=3", "--timeout-ms", "250", "--", "http://localhost:8080/"]);
        let opts = options_from(&args).unwrap();
        assert_eq!(opts.start, "http://localhost:8080/");
        assert!(opts.check_external && !args.json);
        assert_eq!((opts.max_pages, opts.max_sitemap_urls, opts.timeout_ms), (100, 3, 250));
    }

    #[test]
    fn unusable_arguments_are_refused() {
        assert!(options_from(&crawl_args(&["ftp://example.com/"])).is_err());
        assert!(options_from(&crawl_args(&["--max-pages", "0", "https://example.com/"])).is_err());
        assert!(parse_args::<&str>(&[]).is_err());
        assert!(parse_args(&["--max-pages", "lots", "https://example.com/"]).is_err());
        assert!(parse_args(&["--max-pages"]).is_err());
        assert!(parse_args(&["--json=yes", "https://example.com/"]).is_err());
        assert!(parse_args(&["--depth", "2", "https://example.com/"]).is_err());
        assert!(parse_args(&["https://example.com/", "https://example.org/"]).is_err());
    }

    #[test]
    fn help_and_version_win_over_other_arguments() {
        assert_eq!(parse_args(&["--help"]), Ok(Command::Help));
        assert_eq!(parse_args(&["https://example.com/", "-h"]), Ok(Command::Help));
        assert_eq!(parse_args(&["--version"]), Ok(Command::Version));
        assert_eq!(parse_args(&["-V"]), Ok(Command::Version));
    }
}
