//! From arcgentic 2.x: its unfinished round becomes a ticket draft, its check a gate.
//! Nothing of 2.x is changed or deleted, and what cannot be carried over is said.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::Deserialize;

use crate::config::{self, Config};
use crate::count;
use crate::flow::Flow;
use crate::git;
use crate::ticket::{self, Client};

const STATE: &str = ".agentic-rounds/state.yaml";

// Only what is used is read. Everything is text, so a round called 1.10 stays 1.10.

#[derive(Deserialize)]
struct Old {
    #[serde(default)]
    project: Project,
    current_round: Option<Round>,
    #[serde(default)]
    mandates: Vec<Mandate>,
    #[serde(default)]
    lessons: Vec<serde::de::IgnoredAny>,
    #[serde(default)]
    active_debts: Debts,
}

#[derive(Deserialize, Default)]
struct Project {
    verification_command: Option<String>,
    arcgentic_v2: Option<V2>,
}

#[derive(Deserialize)]
struct V2 {
    host: Option<String>,
    project_plan: Option<Plan>,
}

#[derive(Deserialize)]
struct Plan {
    #[serde(default)]
    phases: Vec<Phase>,
}

#[derive(Deserialize)]
struct Phase {
    #[serde(default)]
    rounds: Vec<Planned>,
}

#[derive(Deserialize)]
struct Planned {
    id: String,
    status: Option<String>,
    handoff: Option<String>,
}

#[derive(Deserialize)]
struct Round {
    id: String,
    state: String,
    handoff_doc: Option<Doc>,
    self_audit_doc: Option<Doc>,
    audit_verdict: Option<Verdict>,
    #[serde(default)]
    dev_commits: Vec<String>,
}

#[derive(Deserialize)]
struct Doc {
    path: Option<String>,
}

#[derive(Deserialize)]
struct Verdict {
    path: Option<String>,
    #[serde(default)]
    findings: Vec<Finding>,
}

#[derive(Deserialize)]
struct Finding {
    id: String,
    priority: Option<String>,
    summary: Option<String>,
    evidence: Option<String>,
    expected: Option<String>,
    actual: Option<String>,
    recommended_fix: Option<String>,
    verification: Option<String>,
}

#[derive(Deserialize)]
struct Mandate {
    location: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Debts {
    p0: usize,
    p1: usize,
    p2: usize,
    p3: usize,
}

impl Round {
    /// 2.x starts with a round that has no name yet.
    fn is_open(&self) -> bool {
        !self.id.trim().is_empty() && !matches!(self.state.as_str(), "passed" | "closed")
    }

    fn plan(&self) -> Option<&str> {
        self.handoff_doc.as_ref()?.path.as_deref()
    }

    fn findings(&self) -> &[Finding] {
        self.audit_verdict.as_ref().map_or(&[], |v| &v.findings)
    }
}

/// On one line, so text from the old file cannot start a section of the ticket.
fn flat(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn bullets(items: impl IntoIterator<Item = String>) -> String {
    items.into_iter().map(|i| format!("- {i}\n")).collect()
}

fn background(round: &Round) -> String {
    let mut s = format!(
        "Continues 2.x round {}, which stood at `{}`.\n",
        flat(&round.id),
        flat(&round.state)
    );
    if !round.dev_commits.is_empty() {
        s.push_str("\nCommits so far:\n");
        s.push_str(&bullets(
            round.dev_commits.iter().map(|c| format!("`{}`", flat(c))),
        ));
    }
    s
}

fn to_do(round: &Round) -> String {
    if !round.findings().is_empty() {
        return bullets(round.findings().iter().map(|f| {
            let mut s = flat(&f.id);
            if let Some(p) = &f.priority {
                let _ = write!(s, " ({})", flat(p));
            }
            let _ = write!(s, ": {}", flat(f.summary.as_deref().unwrap_or_default()));
            if let Some(e) = &f.evidence {
                let _ = write!(s, " ({})", flat(e));
            }
            for (name, text) in [
                ("Expected: ", &f.expected),
                ("Actual: ", &f.actual),
                ("", &f.recommended_fix),
            ] {
                if let Some(text) = text {
                    let _ = write!(s, ". {name}{}", flat(text).trim_end_matches('.'));
                }
            }
            s
        }));
    }
    match round.plan() {
        Some(plan) if round.dev_commits.is_empty() => format!("- Carry out `{}`.\n", flat(plan)),
        Some(plan) => format!(
            "- Compare the commits above with `{}` and finish what is missing.\n",
            flat(plan)
        ),
        None => String::new(),
    }
}

/// Documents of the round and rules of the project, as they were named.
fn to_read(old: &Old, round: &Round) -> Vec<String> {
    let doc = |d: &Option<Doc>| d.as_ref().and_then(|d| d.path.clone());
    let verdict = round.audit_verdict.as_ref().and_then(|v| v.path.clone());
    let docs = [doc(&round.handoff_doc), doc(&round.self_audit_doc), verdict];
    let rules = old.mandates.iter().map(|m| m.location.clone());
    let mut out: Vec<String> = Vec::new();
    for path in docs.into_iter().chain(rules).flatten() {
        let path = flat(&path);
        if !path.is_empty() && !out.contains(&path) {
            out.push(path);
        }
    }
    out
}

/// The heading of the round's plan, when it says more than the round's name.
fn title(top: &Path, round: &Round) -> String {
    let id = flat(&round.id);
    let heading = round
        .plan()
        .and_then(|p| std::fs::read_to_string(top.join(p)).ok())
        .and_then(|text| {
            let line = text.lines().find_map(|l| l.strip_prefix("# "))?;
            Some(flat(line))
        })
        .filter(|h| !h.is_empty() && *h != id);
    match heading {
        Some(h) if h.starts_with(&id) => h,
        Some(h) => format!("{id}: {h}"),
        None => id,
    }
}

/// Rounds that were planned and never started, with their plans.
fn planned(old: &Old) -> Vec<String> {
    let current = old.current_round.as_ref().map(|r| r.id.as_str());
    let plan = old.project.arcgentic_v2.as_ref();
    plan.and_then(|v| v.project_plan.as_ref())
        .into_iter()
        .flat_map(|p| &p.phases)
        .flat_map(|p| &p.rounds)
        .filter(|r| !matches!(r.status.as_deref(), Some("passed" | "closed")))
        .filter(|r| Some(r.id.as_str()) != current)
        .map(|r| match &r.handoff {
            Some(h) => format!("{} ({h})", r.id),
            None => r.id.clone(),
        })
        .collect()
}

/// The ticket an earlier run made for this round.
fn earlier(dir: &Path, marker: &str) -> Result<Option<PathBuf>> {
    if !dir.is_dir() {
        return Ok(None);
    }
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.extension().is_some_and(|e| e == "md")
            && std::fs::read_to_string(&path)?.contains(marker)
        {
            return Ok(Some(path));
        }
    }
    Ok(None)
}

/// Copies 2.x made for Codex. They tell it to run commands that are gone.
fn copied_skills(codex_home: &Path) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(codex_home.join("skills"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| {
            let name = e.file_name();
            let name = name.to_string_lossy();
            name == "arcgentic" || name.starts_with("arcgentic-")
        })
        .map(|e| e.path().display().to_string())
        .collect();
    out.sort();
    out
}

fn new_config(check: Option<&str>) -> String {
    let gate = match check {
        Some(run) => format!("[gates.check]\nrun = {}\n", toml::Value::from(run)),
        None => "# [gates.test]\n# run = \"the command that tests this project\"\n".into(),
    };
    format!("# How arcgentic works on this repository. Tickets cannot change this file.\n\n{gate}")
}

pub fn run(flow: &Flow, to: Option<Client>) -> Result<String> {
    let top = &flow.top;
    // 2.x keeps its state out of git, so a linked worktree does not have it.
    let file = [top, &flow.root]
        .into_iter()
        .map(|dir| dir.join(STATE))
        .find(|f| f.is_file())
        .with_context(|| format!("no 2.x state file ({STATE}) in {}", top.display()))?;
    let old: Old = serde_saphyr::from_str(&std::fs::read_to_string(&file)?)
        .map_err(|e| anyhow::anyhow!("read {}: {e}", file.display()))?;

    let check = old.project.verification_command.as_deref();
    let check = check.map(str::trim).filter(|c| !c.is_empty());
    let config_file = top.join(config::FILE);
    let has_config = config_file.try_exists()?;
    let config_text = match has_config {
        true => std::fs::read_to_string(&config_file)?,
        false => new_config(check),
    };
    let config = Config::parse(&config_text)?;

    let mut said: Vec<String> = Vec::new();
    let mut draft = None;
    match old.current_round.as_ref().filter(|r| r.is_open()) {
        None => said.push("No unfinished round, so there is no ticket to write.".into()),
        Some(round) => {
            let marker = format!("Continues 2.x round {}, ", flat(&round.id));
            if let Some(file) = earlier(&top.join(&config.tickets_dir), &marker)? {
                bail!("round {} is already a ticket: {}", round.id, file.display());
            }
            let host = old.project.arcgentic_v2.as_ref();
            let to = to.or_else(|| match host?.host.as_deref()? {
                "codex" => Some(Client::Codex),
                "claude-code-broker" => Some(Client::Claude),
                _ => None,
            });
            let to = to.context(
                "the 2.x state does not say which app did the work; add --to codex or --to claude",
            )?;
            draft = Some((round, to));
        }
    }

    // Everything that can be refused was; from here on files are written.
    if has_config {
        if let Some(run) = check.filter(|c| !config.gates.values().any(|g| g.run == *c)) {
            said.push(format!(
                "arcgentic.toml was kept. The check 2.x ran is not a gate in it: {run}"
            ));
        }
    } else {
        std::fs::write(&config_file, config_text)?;
        said.push(match check {
            Some(run) => format!("Wrote arcgentic.toml; gate `check` runs: {run}"),
            None => "Wrote arcgentic.toml. 2.x had no check command: add a gate to it.".into(),
        });
    }

    let mut next = "Next: commit arcgentic.toml.".to_string();
    if let Some((round, to)) = draft {
        let read = to_read(&old, round);
        let acceptance = bullets(round.findings().iter().filter_map(|f| {
            let how = f.verification.as_deref()?;
            Some(format!("{}: {}", flat(&f.id), flat(how)))
        }));
        let body = ticket::Body {
            background: background(round),
            read_first: bullets(read.iter().map(|p| format!("`{p}`"))),
            to_do: to_do(round),
            acceptance,
        };
        let (id, file) = flow.write_ticket(&title(top, round), to, &body)?;
        said.push(format!("Wrote {}", file.display()));

        let missing: Vec<&str> = read
            .iter()
            .map(|p| p.split('#').next().unwrap_or(p))
            .filter(|p| !git::ok(top, &["cat-file", "-e", &format!("HEAD:./{p}")]))
            .collect();
        if !missing.is_empty() {
            said.push(format!(
                "Named in the ticket but not committed here, so its session will not have them: {}",
                missing.join(", ")
            ));
        }
        next = format!(
            "Next: commit arcgentic.toml, then fill in what is open in the ticket; \
             `arcgentic ticket check {id}` lists it."
        );
    }

    let planned = planned(&old);
    if !planned.is_empty() {
        said.push(format!(
            "Planned but not started; write tickets for them when their turn comes: {}",
            planned.join(", ")
        ));
    }
    let debts = &old.active_debts;
    let left: Vec<String> = [
        (old.lessons.len(), "lesson"),
        (old.mandates.len(), "mandate"),
        (debts.p0 + debts.p1 + debts.p2 + debts.p3, "debt"),
    ]
    .into_iter()
    .filter(|(n, _)| *n > 0)
    .map(|(n, what)| count(n, what))
    .collect();
    if !left.is_empty() {
        said.push(format!(
            "3.0 keeps no list of these; they stay in {STATE}: {}",
            left.join(", ")
        ));
    }
    let copies = copied_skills(&flow.codex.home);
    if !copies.is_empty() {
        said.push(format!(
            "2.x copied these skills into Codex. They name commands that are gone, so delete \
             them:\n  {}",
            copies.join("\n  ")
        ));
    }
    said.push(next);
    Ok(said.join("\n"))
}

/// What to use in place of a command that 3.0 no longer has.
pub fn instead(command: &str) -> Option<&'static str> {
    Some(match command {
        "plan-round-impl" | "validate-handoff" => {
            "use `arcgentic ticket new` and `arcgentic ticket check`"
        }
        "execute-round-impl"
        | "orchestrator-dispatch"
        | "v2-session-plan"
        | "v2-record-session"
        | "v2-dispatch-role"
        | "v2-return-signal"
        | "claude-code-broker"
        | "session-mode" => "use `arcgentic dispatch` and `arcgentic wait`",
        "quality-gate-enforce" => {
            "write the commands as gates in arcgentic.toml and use `arcgentic gate <name>`"
        }
        "audit-check" | "verdict-completeness" | "close-round" => {
            "use `arcgentic collect`, then `arcgentic accept` or `arcgentic reject`"
        }
        "cross-session-handoff" => "use `arcgentic status`",
        "codify-lesson" | "round-boundary-lesson-scan" => "use `arcgentic lesson`",
        "source-intake"
        | "capability-registry"
        | "spec-governance"
        | "agency-roster"
        | "v1-release-readiness" => {
            "nothing replaces it; 2.x still has it: pipx install 'arcgentic<3'"
        }
        "install-codex-local" | "bundle-root" => {
            "install the plugin: codex plugin marketplace add Arch1eSUN/Arcgentic@v3"
        }
        "python" => "arcgentic is one program now, so leave out `python --`",
        _ => return None,
    })
}
