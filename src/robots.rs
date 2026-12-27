//! Reads robots.txt ([RFC 9309](https://www.rfc-editor.org/rfc/rfc9309)) and answers whether the
//! crawler may fetch a URL.

use url::Url;

/// The name the crawler looks for in `User-agent` lines: the product token of
/// [`USER_AGENT`](crate::USER_AGENT).
pub const ROBOTS_AGENT: &str = "rust-seo-crawler";

/// One `Allow` or `Disallow` line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RobotsRule {
    pub allow: bool,
    /// The path pattern, which may use `*` for any run of characters and end with `$`.
    pub pattern: String,
}

/// The robots.txt rules that apply to the crawler. No rules means everything is allowed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Robots {
    pub rules: Vec<RobotsRule>,
}

impl Robots {
    /// Rules that disallow every path, for a site whose robots.txt could not be read
    /// (RFC 9309 2.3.1.4).
    pub fn disallow_all() -> Robots {
        Robots { rules: vec![RobotsRule { allow: false, pattern: "/".to_string() }] }
    }

    /// Whether the crawler may fetch `url`. The rule with the longest matching pattern decides,
    /// and `Allow` wins a tie. `/robots.txt` itself is always allowed.
    pub fn allows(&self, url: &str) -> bool {
        let Ok(parsed) = Url::parse(url) else {
            return true;
        };
        let mut target = parsed.path().to_string();
        if let Some(q) = parsed.query() {
            target.push('?');
            target.push_str(q);
        }
        if target == "/robots.txt" {
            return true;
        }
        let mut best: Option<(usize, bool)> = None;
        for rule in &self.rules {
            if !pattern_matches(&rule.pattern, &target) {
                continue;
            }
            let n = rule.pattern.len();
            let wins = match best {
                None => true,
                Some((len, _)) => n > len || (n == len && rule.allow),
            };
            if wins {
                best = Some((n, rule.allow));
            }
        }
        best.is_none_or(|(_, allow)| allow)
    }
}

/// The rules in `src` for the crawler named `agent` (lowercase). Groups naming `agent` are
/// combined and win; without one, groups for `*` apply. `User-agent: rust-seo-crawler/0.1` names
/// `agent` too.
pub fn parse_robots(src: &str, agent: &str) -> Robots {
    let mut mine = Vec::new();
    let mut star = Vec::new();
    let mut named = false;
    let mut in_mine = false;
    let mut in_star = false;
    // Consecutive User-agent lines start one group; a rule line ends the list of agents.
    let mut reading_agents = false;
    for raw in src.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let key = key.trim().to_ascii_lowercase();
        let value = value.trim();
        if key == "user-agent" {
            if !reading_agents {
                in_mine = false;
                in_star = false;
            }
            reading_agents = true;
            let name = value.to_ascii_lowercase();
            let token = name.split('/').next().unwrap_or("").trim();
            if token == agent {
                in_mine = true;
                named = true;
            } else if token == "*" {
                in_star = true;
            }
            continue;
        }
        reading_agents = false;
        if key != "allow" && key != "disallow" {
            continue;
        }
        // An empty `Disallow:` allows everything, which is what having no rule means.
        if value.is_empty() {
            continue;
        }
        let rule = RobotsRule { allow: key == "allow", pattern: value.to_string() };
        if in_mine {
            mine.push(rule.clone());
        }
        if in_star {
            star.push(rule);
        }
    }
    Robots { rules: if named { mine } else { star } }
}

/// Whether a comma-separated list of robots directives, such as `noindex, follow`, contains
/// `noindex` or `none`.
pub fn has_noindex(directives: &str) -> bool {
    directives.split(',').any(|part| {
        let d = part.trim();
        d.eq_ignore_ascii_case("noindex") || d.eq_ignore_ascii_case("none")
    })
}

/// Whether any `X-Robots-Tag` header value marks the response noindex for the crawler named
/// `agent`. A value such as `googlebot: noindex` applies only to the agent it names.
pub fn header_noindex<S: AsRef<str>>(values: &[S], agent: &str) -> bool {
    values.iter().any(|raw| {
        let value = raw.as_ref().to_ascii_lowercase();
        let Some((prefix, rest)) = value.split_once(':') else {
            return has_noindex(&value);
        };
        let prefix = prefix.trim();
        // `unavailable_after: date` and `max-snippet: 0` are directives, not agent names.
        let is_directive = prefix == "unavailable_after" || prefix.starts_with("max-");
        let names_agent = !prefix.is_empty() && !prefix.contains(',') && !is_directive;
        if names_agent {
            prefix == agent && has_noindex(rest)
        } else {
            has_noindex(&value)
        }
    })
}

/// Whether `pattern` matches the start of `path`, where `*` matches any run of bytes and a final
/// `$` makes the pattern match the whole path.
fn pattern_matches(pattern: &str, path: &str) -> bool {
    let anchored = pattern.ends_with('$');
    let pattern = pattern.as_bytes();
    let path = path.as_bytes();
    let p_len = if anchored { pattern.len() - 1 } else { pattern.len() };
    let mut pi = 0;
    let mut si = 0;
    // The `*` to retry from, and how much of `path` it currently swallows up to.
    let mut star: Option<usize> = None;
    let mut mark = 0;
    loop {
        if pi < p_len && pattern[pi] == b'*' {
            star = Some(pi);
            mark = si;
            pi += 1;
            continue;
        }
        if pi == p_len && (!anchored || si == path.len()) {
            return true;
        }
        if pi < p_len && si < path.len() && pattern[pi] == path[si] {
            pi += 1;
            si += 1;
            continue;
        }
        let Some(star_at) = star else {
            return false;
        };
        if mark >= path.len() {
            return false;
        }
        mark += 1;
        si = mark;
        pi = star_at + 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_crawlers_own_group_wins_over_the_star_group() {
        let r = parse_robots(
            "# Everyone stays out of /private
User-agent: *
Disallow: /private

User-agent: Googlebot
User-agent: Rust-SEO-Crawler/0.1
Disallow: /drafts/   # only us and Google
",
            ROBOTS_AGENT,
        );
        assert!(!r.allows("https://example.com/drafts/one"));
        // The * group does not apply once a group names the crawler.
        assert!(r.allows("https://example.com/private"));
        assert!(r.allows("https://example.com/drafts"));

        let other = parse_robots(
            "User-agent: *\nDisallow: /private\n\nUser-agent: Googlebot\nDisallow: /drafts/\n",
            ROBOTS_AGENT,
        );
        assert!(!other.allows("https://example.com/private/x"));
        assert!(other.allows("https://example.com/drafts/one"));
    }

    #[test]
    fn the_longest_matching_rule_decides_and_allow_wins_a_tie() {
        let r = parse_robots(
            "User-agent: *
Disallow: /shop
Allow: /shop/public
Disallow: /a
Allow: /a
",
            ROBOTS_AGENT,
        );
        assert!(!r.allows("https://example.com/shop/cart"));
        assert!(!r.allows("https://example.com/shopping"));
        assert!(r.allows("https://example.com/shop/public/item"));
        assert!(r.allows("https://example.com/a/b"));
        assert!(r.allows("https://example.com/"));
    }

    #[test]
    fn wildcards_end_anchors_and_query_strings() {
        let r = parse_robots(
            "user-agent: *
disallow: /*.pdf$
disallow: /search?
disallow: /*/edit
",
            ROBOTS_AGENT,
        );
        assert!(!r.allows("https://example.com/files/report.pdf"));
        assert!(r.allows("https://example.com/files/report.pdf?download=1"));
        assert!(!r.allows("https://example.com/search?q=shoes"));
        assert!(r.allows("https://example.com/search"));
        assert!(!r.allows("https://example.com/posts/7/edit"));
        assert!(r.allows("https://example.com/edit"));
    }

    #[test]
    fn an_empty_disallow_an_unknown_file_and_robots_txt_itself_are_allowed() {
        let empty = parse_robots("User-agent: *\nDisallow:\n", ROBOTS_AGENT);
        assert!(empty.rules.is_empty() && empty.allows("https://example.com/anything"));
        assert!(parse_robots("<html>not robots</html>", ROBOTS_AGENT).allows("https://example.com/x"));

        let all = Robots::disallow_all();
        assert!(!all.allows("https://example.com/"));
        assert!(all.allows("https://example.com/robots.txt"));
    }

    #[test]
    fn rules_are_read_from_windows_line_endings() {
        let r = parse_robots("User-agent: *\r\nDisallow: /tmp\r\n", ROBOTS_AGENT);
        assert!(!r.allows("https://example.com/tmp/x"));
        assert!(r.allows("https://example.com/other"));
    }

    #[test]
    fn x_robots_tag_values_mark_a_response_noindex_unless_they_name_another_crawler() {
        assert!(header_noindex(&["noindex"], ROBOTS_AGENT));
        assert!(header_noindex(&["nofollow", "NONE"], ROBOTS_AGENT));
        assert!(header_noindex(&["Rust-SEO-Crawler: noindex"], ROBOTS_AGENT));
        assert!(header_noindex(&["noindex, unavailable_after: 2027-01-01"], ROBOTS_AGENT));
        assert!(!header_noindex(&["googlebot: noindex"], ROBOTS_AGENT));
        assert!(!header_noindex(&["unavailable_after: 2027-01-01", "max-snippet: 0"], ROBOTS_AGENT));
        assert!(!header_noindex(&["nofollow, noarchive"], ROBOTS_AGENT));
        assert!(!header_noindex::<&str>(&[], ROBOTS_AGENT));
    }
}
