//! Reasons for sending work back that come up in more than one ticket. Matching is by
//! shared words only: it points the lead at a pattern, it does not judge.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use crate::count;

/// Words too common to say anything about a reason.
const COMMON: [&str; 42] = [
    "a", "again", "also", "an", "and", "are", "as", "at", "be", "but", "by", "can", "do", "does",
    "file", "for", "from", "has", "in", "is", "it", "its", "line", "must", "no", "not", "now",
    "of", "on", "or", "should", "still", "that", "the", "there", "this", "to", "was", "when",
    "where", "which", "with",
];

struct Group {
    words: BTreeSet<String>,
    /// Ticket and what was said there, oldest first.
    said: Vec<(String, String)>,
}

impl Group {
    fn tickets(&self) -> BTreeSet<&str> {
        self.said.iter().map(|(id, _)| id.as_str()).collect()
    }
}

/// `rejections` holds the ticket and the full reason, oldest first.
pub fn report(rejections: &[(String, String)]) -> String {
    if rejections.is_empty() {
        return "Nothing was rejected in this project yet.".into();
    }
    let mut groups: Vec<Group> = Vec::new();
    for (id, reason) in rejections {
        for point in points(reason) {
            let words = words(&point);
            let said = (id.clone(), point);
            match groups.iter_mut().find(|g| alike(&g.words, &words)) {
                Some(g) => g.said.push(said),
                None => groups.push(Group {
                    words,
                    said: vec![said],
                }),
            }
        }
    }
    groups.retain(|g| g.tickets().len() > 1);
    // Stable, so equally frequent reasons stay in the order they first came up.
    groups.sort_by_key(|g| std::cmp::Reverse(g.tickets().len()));
    if groups.is_empty() {
        return format!(
            "No reason came back in a second ticket ({} so far).",
            count(rejections.len(), "rejection")
        );
    }
    let mut out = format!(
        "{} came back in more than one ticket:",
        count(groups.len(), "reason")
    );
    for (i, g) in groups.iter().enumerate() {
        let tickets: Vec<&str> = g.tickets().into_iter().collect();
        let _ = write!(out, "\n\n{}. {}", i + 1, tickets.join(", "));
        for (id, text) in &g.said {
            let _ = write!(out, "\n   {id}: {text}");
        }
    }
    out.push_str(
        "\n\nStop each one at its source: a gate in arcgentic.toml if a command can catch it, \
         otherwise a rule in the project's CLAUDE.md or AGENTS.md. Propose it to the user first.",
    );
    out
}

fn alike(a: &BTreeSet<String>, b: &BTreeSet<String>) -> bool {
    let shared = a.intersection(b).count();
    shared >= 2 && shared * 2 >= a.len().min(b.len())
}

/// The separate points of a reason: list items and paragraphs, without code blocks.
fn points(reason: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut open = false;
    let mut fenced = false;
    for line in reason.lines().map(str::trim) {
        if line.starts_with("```") {
            fenced = !fenced;
            open = false;
        } else if fenced || line.is_empty() {
            open = false;
        } else if let Some(item) = list_item(line) {
            out.push(item.into());
            open = true;
        } else if let Some(last) = out.last_mut().filter(|_| open) {
            last.push(' ');
            last.push_str(line);
        } else {
            out.push(line.into());
            open = true;
        }
    }
    out
}

/// `- text`, `* text`, `1. text` or `1) text`.
fn list_item(line: &str) -> Option<&str> {
    let rest = line.trim_start_matches(|c: char| c.is_ascii_digit());
    let marks: &[&str] = if rest.len() < line.len() {
        &[". ", ") ", "、"]
    } else {
        &["- ", "* "]
    };
    marks
        .iter()
        .find_map(|m| rest.strip_prefix(m))
        .map(str::trim)
}

/// Lower-case words. Scripts written without spaces count by pairs of characters.
fn words(text: &str) -> BTreeSet<String> {
    let text = text.to_lowercase();
    let mut out = BTreeSet::new();
    for run in text.split(|c: char| !c.is_alphanumeric()) {
        for part in run.split_inclusive(|c: char| !c.is_ascii()) {
            let word = part.trim_end_matches(|c: char| !c.is_ascii());
            if word.len() > 1 && !COMMON.contains(&word) {
                out.insert(word.to_string());
            }
        }
        let chars: Vec<char> = run.chars().collect();
        for pair in chars.windows(2).filter(|p| p.iter().all(|c| !c.is_ascii())) {
            out.insert(pair.iter().collect());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn points_are_list_items_and_paragraphs() {
        let said = "Two things:\n\n1. The port is\n   fixed.\n2) 没有翻译\n\n```\ncode - x\n```\nLast\none.";
        assert_eq!(
            points(said),
            ["Two things:", "The port is fixed.", "没有翻译", "Last one."]
        );
        // A version at the start of a sentence is not a list number.
        assert_eq!(points("3.0 breaks this"), ["3.0 breaks this"]);
    }

    #[test]
    fn mixed_text_counts_words_and_pairs() {
        let got: Vec<String> = words("The API 没有 port80").into_iter().collect();
        assert_eq!(got, ["api", "port80", "没有"]);
    }
}
