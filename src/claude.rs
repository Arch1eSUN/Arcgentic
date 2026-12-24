//! Everything that touches the Claude desktop app and its session records.

use std::path::{Path, PathBuf};

use anyhow::Result;

use crate::codex::{find_bytes, modified_ms, open_link, records, url_encode, walk};
use crate::round::{Phase, Round};

pub struct Claude {
    /// `~/.claude`, where sessions are recorded.
    pub home: PathBuf,
    pub opener: PathBuf,
}

impl Claude {
    /// A new session with the message filled in; the user presses send. The link
    /// takes no model or effort, and the text arrives marked as pasted, so it
    /// only points at the ticket file.
    pub fn prefill(&self, folder: &Path, message: &str) -> Result<()> {
        let link = format!(
            "claude://code/new?q={}&folder={}",
            url_encode(message),
            url_encode(&folder.to_string_lossy())
        );
        open_link(&self.opener, &link, false)
    }

    /// `known` = this session asked for the ticket itself, through `arcgentic next`.
    pub fn round(
        &self,
        session: &str,
        reference: &str,
        ticket: &str,
        known: bool,
    ) -> Result<Round> {
        let mut round = Round::new(reference, ticket);
        if let Some(file) = self.record_of(session) {
            for record in records(&file)? {
                round.feed_claude(&record, known);
            }
        }
        Ok(round)
    }

    pub fn record_of(&self, session: &str) -> Option<PathBuf> {
        let name = format!("{session}.jsonl");
        let mut file = None;
        self.sessions(&mut |p| {
            if p.file_name().is_some_and(|n| *n == *name) {
                file = Some(p.to_path_buf());
            }
        });
        file
    }

    /// The session a user started from a prefilled chat.
    pub fn session_with(&self, reference: &str, since_ms: i64) -> Option<String> {
        let mut found = None;
        self.sessions(&mut |path| {
            if found.is_some()
                || modified_ms(path) < since_ms
                || !std::fs::read(path).is_ok_and(|b| find_bytes(&b, reference.as_bytes()))
            {
                return;
            }
            let mut r = Round::new(reference, "");
            for record in records(path).unwrap_or_default() {
                r.feed_claude(&record, false);
            }
            if r.phase(0) != Phase::Waiting {
                found = path.file_stem().map(|s| s.to_string_lossy().into_owned());
            }
        });
        found
    }

    /// Main session records only: `projects/<folder>/<session>.jsonl`.
    fn sessions(&self, each: &mut dyn FnMut(&Path)) {
        let projects = self.home.join("projects");
        walk(&projects, &mut |p| {
            if p.parent().and_then(Path::parent) == Some(projects.as_path()) {
                each(p);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_worker_is_found_by_what_it_was_sent_and_subagents_are_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("projects/-work-app");
        std::fs::create_dir_all(project.join("s0/subagents")).unwrap();
        let line = "{\"type\":\"user\",\"message\":{\"content\":\"ref abc\"}}\n";
        let printed = "{\"type\":\"user\",\"message\":{\"content\":[{\"type\":\"tool_result\",\"content\":\"abc\"}]}}\n";
        std::fs::write(project.join("s0/subagents/agent.jsonl"), line).unwrap();
        std::fs::write(project.join("lead.jsonl"), printed).unwrap();
        let c = Claude {
            home: dir.path().into(),
            opener: "true".into(),
        };
        assert_eq!(c.session_with("abc", 0), None);
        std::fs::write(project.join("worker.jsonl"), line).unwrap();
        assert_eq!(c.session_with("abc", 0).as_deref(), Some("worker"));
        assert_eq!(c.session_with("abc", i64::MAX), None);
        assert_eq!(
            c.round("worker", "abc", "T-1", false).unwrap().phase(0),
            Phase::Running
        );
    }
}
