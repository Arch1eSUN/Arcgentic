//! Everything that touches the Claude desktop app and its session records.

use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use serde::Deserialize;

use crate::codex::{created_ms, find_bytes, open_link, records, url_encode, walk};
use crate::round::{Phase, Round};

/// The levels the app's own tool for sessions takes.
pub const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

pub fn check_effort(effort: &str) -> Result<()> {
    if !EFFORTS.contains(&effort) {
        bail!(
            "Claude has no effort `{effort}`; it offers {}",
            EFFORTS.join(", ")
        );
    }
    Ok(())
}

pub struct Claude {
    /// `~/.claude`, where sessions are recorded.
    pub home: PathBuf,
    /// Where the app keeps what its sidebar shows. Only read, never written.
    pub app: PathBuf,
    pub opener: PathBuf,
}

/// A session as the app keeps it, in `<account>/<organization>/local_<id>.json`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSession {
    /// The id its record and its commands carry.
    pub cli_session_id: Option<String>,
    /// The folder it was opened in, also after it moved to a worktree.
    pub origin_cwd: PathBuf,
    pub created_at: i64,
    #[serde(default)]
    pub last_activity_at: i64,
    #[serde(default)]
    pub title: String,
    /// What is selected for its next request.
    pub model: Option<String>,
    pub effort: Option<String>,
    pub scheduled_task_id: Option<String>,
}

impl AppSession {
    pub fn runs_with(&self) -> String {
        let parts = [self.model.as_deref(), self.effort.as_deref()];
        parts.into_iter().flatten().collect::<Vec<_>>().join(" ")
    }
}

impl Claude {
    pub fn app_sessions(&self) -> Vec<AppSession> {
        let inside = |dir: PathBuf| {
            let entries = std::fs::read_dir(dir).into_iter().flatten().flatten();
            entries.map(|e| e.path())
        };
        inside(self.app.clone())
            .flat_map(inside)
            .flat_map(inside)
            .filter(|p| p.extension().is_some_and(|e| e == "json"))
            .filter_map(|p| serde_json::from_slice(&std::fs::read(p).ok()?).ok())
            .collect()
    }

    pub fn app_session(&self, session: &str) -> Option<AppSession> {
        let mut all = self.app_sessions().into_iter();
        all.find(|s| s.cli_session_id.as_deref() == Some(session))
    }

    /// Models that sessions on this Mac are set to, the latest first. The app does
    /// not say which others it offers.
    pub fn models(&self) -> Vec<String> {
        let mut all = self.app_sessions();
        all.sort_by_key(|s| std::cmp::Reverse(s.last_activity_at));
        let mut models = Vec::new();
        for model in all.into_iter().filter_map(|s| s.model) {
            if !models.contains(&model) {
                models.push(model);
            }
        }
        models
    }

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
                || created_ms(path) < since_ms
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
            app: "/nowhere".into(),
            opener: "true".into(),
        };
        assert_eq!(c.session_with("abc", 0), None);
        std::fs::write(project.join("worker.jsonl"), line).unwrap();
        assert_eq!(c.session_with("abc", 0).as_deref(), Some("worker"));
        assert_eq!(c.session_with("abc", i64::MAX), None);
        // One that was there before and went on since, such as any other long session.
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(60);
        let worker = std::fs::File::options()
            .append(true)
            .open(project.join("worker.jsonl"));
        worker.unwrap().set_modified(later).unwrap();
        assert_eq!(c.session_with("abc", crate::store::now_ms() + 1000), None);
        assert_eq!(
            c.round("worker", "abc", "T-1", false).unwrap().phase(0),
            Phase::Running
        );
    }
}
