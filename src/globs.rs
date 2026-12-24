//! Path patterns: which files a ticket may touch, and whether two tickets collide.

use anyhow::{Context, Result};
use globset::{GlobBuilder, GlobSet, GlobSetBuilder};

const WILDCARDS: [char; 4] = ['*', '?', '[', '{'];

pub fn set(patterns: &[String]) -> Result<GlobSet> {
    let mut b = GlobSetBuilder::new();
    for p in patterns {
        b.add(
            GlobBuilder::new(p)
                .literal_separator(true)
                .build()
                .with_context(|| format!("bad path pattern `{p}`"))?,
        );
    }
    Ok(b.build()?)
}

fn literal_prefix(pattern: &str) -> &str {
    match pattern.find(WILDCARDS) {
        Some(at) => &pattern[..at],
        None => pattern,
    }
}

/// Could one file match both patterns?
///
/// shortcut: two wildcard patterns are compared by the text before their first
/// wildcard, so `src/**/a.rs` and `src/**/b.rs` count as overlapping. That only
/// ever refuses too much; intersect the patterns properly if it gets in the way.
pub fn overlap(a: &str, b: &str) -> bool {
    let matches = |glob: &str, file: &str| set(&[glob.into()]).is_ok_and(|s| s.is_match(file));
    match (a.contains(WILDCARDS), b.contains(WILDCARDS)) {
        (false, false) => a == b,
        (true, false) => matches(a, b),
        (false, true) => matches(b, a),
        (true, true) => {
            let (a, b) = (literal_prefix(a), literal_prefix(b));
            a.starts_with(b) || b.starts_with(a)
        }
    }
}

/// Is everything `ticket` can match also matched by `owner`?
pub fn covers(owner: &str, ticket: &str) -> bool {
    if owner == ticket || owner == "**" {
        return true;
    }
    if !ticket.contains(WILDCARDS) {
        return set(&[owner.into()]).is_ok_and(|s| s.is_match(ticket));
    }
    owner.strip_suffix("**").is_some_and(|folder| {
        folder.ends_with('/')
            && !folder.contains(WILDCARDS)
            && literal_prefix(ticket).starts_with(folder)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_star_stays_inside_one_folder() {
        let s = set(&["src/*.rs".into(), "docs/**".into()]).unwrap();
        assert!(s.is_match("src/main.rs"));
        assert!(!s.is_match("src/deep/main.rs"));
        assert!(s.is_match("docs/a/b.md"));
    }

    #[test]
    fn overlap_never_misses_a_shared_file() {
        for (a, b, want) in [
            ("server/**", "server/export/**", true),
            ("server/export/**", "server/import/**", false),
            ("src/a.rs", "src/a.rs", true),
            ("src/a.rs", "src/b.rs", false),
            ("src/*.rs", "src/a.rs", true),
            ("src/*.rs", "src/deep/a.rs", false),
            ("**", "anything", true),
            ("src/**", "src2/**", false),
            ("src/**", "src*/**", true),
        ] {
            assert_eq!(overlap(a, b), want, "{a} vs {b}");
            assert_eq!(overlap(b, a), want, "{b} vs {a}");
        }
    }

    #[test]
    fn an_owner_covers_only_what_lies_inside_its_pattern() {
        for (owner, ticket, want) in [
            ("server/**", "server/export/**", true),
            ("server/**", "server/a.go", true),
            ("server/**", "server/**", true),
            ("server/**", "server2/**", false),
            ("server/**", "ser*/**", false),
            ("server/*.go", "server/a.go", true),
            ("server/*.go", "server/**", false),
            ("**", "web/**", true),
        ] {
            assert_eq!(covers(owner, ticket), want, "{owner} covers {ticket}");
        }
    }

    #[test]
    fn the_literal_prefix_stops_at_the_first_wildcard() {
        assert_eq!(literal_prefix("a/b*/c"), "a/b");
        assert_eq!(literal_prefix("a/b"), "a/b");
    }
}
