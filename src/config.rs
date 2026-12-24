//! `arcgentic.toml`: gates, owners and limits. The user writes it; tickets may not change it.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context, Result};
use serde::Deserialize;

use crate::git;
use crate::ticket::Client;

pub const FILE: &str = "arcgentic.toml";

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub tickets_dir: String,
    pub max_running: usize,
    /// Headings `ticket new` writes: `en` or `zh`.
    pub lang: String,
    pub worktree: Worktree,
    pub gates: BTreeMap<String, Gate>,
    pub owners: Vec<Owner>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            tickets_dir: "docs/tickets".into(),
            max_running: 3,
            lang: "en".into(),
            worktree: Worktree::default(),
            gates: BTreeMap::new(),
            owners: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Worktree {
    /// Runs in a new worktree before the ticket is sent, outside any sandbox.
    pub setup: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Gate {
    pub run: String,
    /// Only one gate with this lock runs on the whole machine at a time.
    pub lock: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Owner {
    pub name: String,
    pub to: Client,
    pub paths: Vec<String>,
}

impl Config {
    pub fn parse(text: &str) -> Result<Self> {
        toml::from_str(text).with_context(|| format!("read {FILE}"))
    }

    /// The file as it is in this folder, for finding tickets.
    pub fn in_folder(top: &Path) -> Result<Self> {
        let path = top.join(FILE);
        let text = std::fs::read_to_string(&path).with_context(|| {
            format!(
                "no {FILE} in {}; arcgentic needs one with at least one [gates.<name>]",
                top.display()
            )
        })?;
        Self::parse(&text)
    }

    /// The file as committed on `base`. Gates and owners always come from here:
    /// read from the ticket's branch, a worker could loosen its own gates.
    pub fn on_base(root: &Path, base: &str) -> Result<Self> {
        let text = git::run(root, &["show", &format!("{base}:{FILE}")])
            .with_context(|| format!("{FILE} is not committed on `{base}`"))?;
        Self::parse(&text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_documented_example() {
        let c = Config::parse(
            r#"
            tickets_dir = "work/tickets"
            [worktree]
            setup = "pnpm install"
            [gates.test-ios]
            run = "scripts/verify.sh"
            lock = "ios-simulator"
            [[owners]]
            name = "backend"
            to = "codex"
            paths = ["server/**"]
            "#,
        )
        .unwrap();
        assert_eq!(c.max_running, 3);
        assert_eq!(c.gates["test-ios"].lock.as_deref(), Some("ios-simulator"));
        assert_eq!(c.owners[0].to, Client::Codex);
    }

    #[test]
    fn a_misspelled_key_is_an_error_not_a_silent_default() {
        let err = Config::parse("max_runing = 5").unwrap_err();
        assert!(format!("{err:#}").contains("max_runing"), "{err:#}");
    }
}
