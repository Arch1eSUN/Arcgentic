//! The ticket file: front matter for the program, five sections for people and models.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::config::Config;
use crate::{claude, globs};

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum, schemars::JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum Client {
    Codex,
    Claude,
}

impl Client {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::Claude => "claude",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "codex" => Some(Self::Codex),
            "claude" => Some(Self::Claude),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    Build,
    /// Read-only review of another ticket's delivered commit.
    Review,
}

/// A block of numbers set aside, such as migrations 0108-0109. Kept as text so
/// leading zeros survive.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Block {
    Number(u64),
    Text(String),
}

impl Block {
    /// Digits of the first number as written, so 0108 is followed by 0110, not 110.
    fn width(&self) -> usize {
        match self {
            Self::Number(_) => 0,
            Self::Text(t) => t.split('-').next().unwrap_or_default().trim().len(),
        }
    }

    /// First and last number, both included.
    pub fn range(&self) -> Result<(u64, u64)> {
        let (from, to) = match self {
            Self::Number(n) => (*n, *n),
            Self::Text(t) => {
                let (from, to) = t.split_once('-').unwrap_or((t, t));
                let number = |s: &str| {
                    s.trim()
                        .parse::<u64>()
                        .with_context(|| format!("`{t}` is not a number or a range like 0108-0109"))
                };
                (number(from)?, number(to)?)
            }
        };
        if from > to {
            bail!("the range {from}-{to} runs backwards");
        }
        Ok((from, to))
    }
}

impl std::fmt::Display for Block {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Self::Number(n) => write!(f, "{n}"),
            Self::Text(t) => f.write_str(t),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spec {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub kind: Kind,
    /// One of `TYPES`, for the names of sessions.
    pub r#type: Option<String>,
    pub to: Client,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub base: Option<String>,
    #[serde(default)]
    pub paths: Vec<String>,
    #[serde(default)]
    pub depends_on: Vec<String>,
    #[serde(default)]
    pub gates: Vec<String>,
    #[serde(default)]
    pub reserves: BTreeMap<String, Block>,
    /// The ticket a `kind: review` ticket looks at.
    pub review_of: Option<String>,
}

pub const TYPES: [&str; 8] = ["FEA", "DES", "FIX", "OPT", "REL", "EXP", "DOC", "RES"];

/// The model and effort the lead chooses for a session.
#[derive(Debug, Default, clap::Args, Deserialize, schemars::JsonSchema)]
pub struct Choice {
    /// Use this model and write it into the ticket; `models` lists them
    #[arg(long)]
    pub model: Option<String>,
    /// Use this reasoning effort and write it into the ticket
    #[arg(long)]
    pub effort: Option<String>,
}

impl Spec {
    /// `gpt-6.3-astra low`, or less where the ticket leaves it to the app.
    pub fn runs_with(&self) -> String {
        match (&self.model, &self.effort) {
            (Some(model), Some(effort)) => format!("{model} {effort}"),
            (Some(model), None) => model.clone(),
            (None, Some(effort)) => format!("effort {effort}"),
            (None, None) => String::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Ticket {
    pub spec: Spec,
    pub body: String,
    pub text: String,
}

/// Each required section, by its English and its Chinese heading.
pub const SECTIONS: [(&str, &str); 5] = [
    ("Background", "背景"),
    ("Read first", "必读"),
    ("Do", "要做"),
    ("Do not", "不做"),
    ("Acceptance", "验收"),
];

impl Ticket {
    pub fn parse(text: &str) -> Result<Self> {
        let rest = text
            .strip_prefix("---\n")
            .context("a ticket starts with a `---` front matter block")?;
        let (front, body) = rest
            .split_once("\n---\n")
            .context("the front matter block is not closed with `---`")?;
        let spec: Spec =
            serde_saphyr::from_str(front).map_err(|e| anyhow::anyhow!("front matter: {e}"))?;
        Ok(Self {
            spec,
            body: body.to_string(),
            text: text.to_string(),
        })
    }

    /// The same ticket with this model and effort in its front matter.
    pub fn with(&self, choice: &Choice) -> Result<Self> {
        let mut text = self.text.clone();
        for (field, value) in [("model", &choice.model), ("effort", &choice.effort)] {
            if let Some(value) = value {
                text = set_field(&text, field, value);
            }
        }
        let new = Self::parse(&text)?;
        let took = |want: &Option<String>, is: &Option<String>| want.is_none() || want == is;
        if !took(&choice.model, &new.spec.model) || !took(&choice.effort, &new.spec.effort) {
            bail!("could not write the model into the ticket; change its front matter yourself");
        }
        Ok(new)
    }

    pub fn section(&self, (en, zh): (&str, &str)) -> Option<&str> {
        let mut found: Option<(usize, usize)> = None;
        let mut fenced = false;
        let mut at = 0;
        for line in self.body.split_inclusive('\n') {
            let start = at;
            at += line.len();
            if line.trim_start().starts_with("```") {
                fenced = !fenced;
            }
            let Some(heading) = line.strip_prefix("## ").filter(|_| !fenced) else {
                continue;
            };
            if let Some((from, _)) = found {
                return Some(self.body[from..start].trim());
            }
            let heading = heading.trim();
            if heading.eq_ignore_ascii_case(en) || heading == zh {
                found = Some((at, at));
            }
        }
        found.map(|(from, _)| self.body[from..].trim())
    }

    /// The one file in `dir` whose front matter carries this id.
    pub fn find(dir: &Path, id: &str) -> Result<(PathBuf, Self)> {
        let mut found: Vec<(PathBuf, Self)> = Vec::new();
        let mut broken = None;
        for entry in std::fs::read_dir(dir).with_context(|| format!("read {}", dir.display()))? {
            let path = entry?.path();
            if path.extension().is_none_or(|e| e != "md") {
                continue;
            }
            let text = std::fs::read_to_string(&path)?;
            match Self::parse(&text) {
                Ok(t) if t.spec.id == id => found.push((path, t)),
                Ok(_) => {}
                Err(e) if text.contains(&format!("id: {id}\n")) => broken = Some((path, e)),
                Err(_) => {}
            }
        }
        match (found.len(), broken) {
            (1, _) => Ok(found.remove(0)),
            (0, Some((path, e))) => Err(e.context(format!("{}", path.display()))),
            (0, None) => bail!("no ticket {id} in {}", dir.display()),
            _ => bail!(
                "{id} is used by more than one file: {}",
                found
                    .iter()
                    .map(|(p, _)| p.file_name().unwrap_or_default().to_string_lossy())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        }
    }
}

/// Replace one line of the front matter, or add it at the end.
fn set_field(text: &str, field: &str, value: &str) -> String {
    let (front, rest) = text.split_at(text.find("\n---\n").unwrap_or(text.len()));
    let key = format!("{field}:");
    let line = format!("{key} {}", Value::from(value));
    let mut lines: Vec<&str> = front.split('\n').collect();
    match lines.iter().position(|l| l.starts_with(&key)) {
        Some(at) => lines[at] = &line,
        None => lines.push(&line),
    }
    lines.join("\n") + rest
}

pub fn valid_id(id: &str) -> bool {
    id.split_once('-').is_some_and(|(name, number)| {
        !name.is_empty()
            && name.bytes().all(|b| b.is_ascii_alphabetic())
            && !number.is_empty()
            && number.bytes().all(|b| b.is_ascii_digit())
    })
}

/// What `check` needs to know about the other tickets of the project.
#[derive(Debug, Clone)]
pub struct Other {
    pub spec: Spec,
    pub merged: bool,
    pub cancelled: bool,
    /// Has a commit that can be reviewed.
    pub delivered: bool,
}

/// Everything that stops this ticket from being sent, in plain words.
pub fn problems(t: &Ticket, config: &Config, others: &[Other]) -> Vec<String> {
    let s = &t.spec;
    let mut out = Vec::new();
    if !valid_id(&s.id) {
        out.push(format!("id `{}` must look like T-012", s.id));
    }
    for name in SECTIONS {
        if t.section(name).is_none_or(str::is_empty) {
            out.push(format!(
                "section `## {}` / `## {}` is missing or empty",
                name.0, name.1
            ));
        }
    }
    if let Some(kind) = s.r#type.as_deref().filter(|t| !TYPES.contains(t)) {
        out.push(format!("type `{kind}` must be one of {}", TYPES.join(", ")));
    }
    match s.to {
        Client::Codex => {
            for (field, value) in [("model", &s.model), ("effort", &s.effort)] {
                if value.as_deref().is_none_or(str::is_empty) {
                    out.push(format!("`{field}` is required for a codex ticket"));
                }
            }
        }
        Client::Claude => {
            if let Some(Err(e)) = s.effort.as_deref().map(claude::check_effort) {
                out.push(e.to_string());
            }
        }
    }
    let others: Vec<&Other> = others
        .iter()
        .filter(|o| o.spec.id != s.id && !o.cancelled)
        .collect();
    for id in &s.depends_on {
        if !others.iter().any(|o| o.spec.id == *id && o.merged) {
            out.push(format!("depends on {id}, which is not merged yet"));
        }
    }
    match s.kind {
        Kind::Build => build_problems(s, config, &others, &mut out),
        Kind::Review => review_problems(s, &others, &mut out),
    }
    out
}

fn build_problems(s: &Spec, config: &Config, others: &[&Other], out: &mut Vec<String>) {
    if s.base.as_deref().is_none_or(str::is_empty) {
        out.push("`base` is required: the branch this is built on and merged into".into());
    }
    if s.gates.is_empty() {
        out.push("name at least one gate; without one nothing can be accepted".into());
    }
    for g in &s.gates {
        if !config.gates.contains_key(g) {
            out.push(format!("gate `{g}` is not in {}", crate::config::FILE));
        }
    }
    if s.paths.is_empty() {
        out.push("`paths` is required: the files this ticket may change".into());
    }
    for p in &s.paths {
        if let Some(why) = path_problem(p, s.to, config) {
            out.push(why);
        }
        for o in others
            .iter()
            .filter(|o| !o.merged && o.spec.kind == Kind::Build)
        {
            if let Some(q) = o.spec.paths.iter().find(|q| globs::overlap(p, q)) {
                out.push(format!(
                    "`{p}` overlaps `{q}` of {}, which is not merged yet",
                    o.spec.id
                ));
            }
        }
    }
    for (kind, block) in &s.reserves {
        match block.range() {
            Ok(range) => out.extend(taken(kind, range, others)),
            Err(e) => out.push(format!("reserves.{kind}: {e}")),
        }
    }
}

fn path_problem(p: &str, to: Client, config: &Config) -> Option<String> {
    if p.starts_with('/') || p.split('/').any(|part| part == "..") {
        return Some(format!("path `{p}` leaves the project"));
    }
    if p.ends_with('/') {
        return Some(format!("path `{p}` matches no file; write `{p}**`"));
    }
    match globs::set(&[p.to_string()]) {
        Err(e) => return Some(format!("{e:#}")),
        Ok(s) if s.is_match(crate::config::FILE) => {
            return Some(format!(
                "path `{p}` reaches {}, which no ticket may change",
                crate::config::FILE
            ));
        }
        Ok(_) => {}
    }
    let allowed = config.owners.is_empty()
        || config
            .owners
            .iter()
            .any(|o| o.to == to && o.paths.iter().any(|q| globs::covers(q, p)));
    (!allowed).then(|| {
        let whose = config
            .owners
            .iter()
            .find(|o| o.paths.iter().any(|q| globs::overlap(q, p)))
            .map(|o| format!("; it belongs to {} ({})", o.name, o.to.as_str()));
        format!(
            "no owner in {} gives `{p}` to {}{}",
            crate::config::FILE,
            to.as_str(),
            whose.unwrap_or_default()
        )
    })
}

/// The next free id after every ticket file in `dir` and every id in `known`,
/// in the style already used: `T-012` is followed by `T-013`.
pub fn next_id(dir: &Path, known: &[String]) -> Result<String> {
    let mut ids = known.to_vec();
    if dir.exists() {
        for entry in std::fs::read_dir(dir)? {
            let path = entry?.path();
            if path.extension().is_some_and(|e| e == "md")
                && let Ok(t) = Ticket::parse(&std::fs::read_to_string(&path)?)
            {
                ids.push(t.spec.id);
            }
        }
    }
    let last = ids
        .iter()
        .filter(|id| valid_id(id))
        .filter_map(|id| id.split_once('-'))
        .filter_map(|(name, digits)| Some((digits.parse::<u64>().ok()?, name, digits.len())))
        .max();
    let (number, name, width) = last.unwrap_or((0, "T", 3));
    Ok(format!("{name}-{:0width$}", number + 1))
}

/// Text for a draft's sections. `Do not` is always the lead's to write.
#[derive(Default)]
pub struct Body {
    pub background: String,
    pub read_first: String,
    pub to_do: String,
    pub acceptance: String,
}

/// A ticket to fill in. What the lead has to decide stays empty, so `check` asks for it.
/// `typed`: the names of the user's sessions need the ticket's type.
pub fn draft(
    id: &str,
    title: &str,
    to: Client,
    base: &str,
    config: &Config,
    body: &Body,
    typed: bool,
) -> String {
    let gates: Vec<&str> = config.gates.keys().map(String::as_str).collect();
    let kind = if typed { "type:\n" } else { "" };
    let zh = config.lang == "zh";
    let texts = [
        &body.background,
        &body.read_first,
        &body.to_do,
        "",
        &body.acceptance,
    ];
    let sections: String = SECTIONS
        .iter()
        .zip(texts)
        .map(|((en, name), text)| format!("\n## {}\n{text}", if zh { name } else { en }))
        .collect();
    format!(
        "---\nid: {id}\ntitle: {}\nkind: build\n{kind}to: {}\nmodel:\neffort:\nbase: {base}\npaths: []\n\
         depends_on: []\ngates: [{}]\nreserves: {{}}\n---\n{sections}",
        Value::from(title),
        to.as_str(),
        gates.join(", "),
    )
}

/// Numbers stay taken after a merge: they are in the code by then.
fn taken(kind: &str, (from, to): (u64, u64), others: &[&Other]) -> Option<String> {
    let used: Vec<(&str, &Block, u64, u64)> = others
        .iter()
        .filter_map(|o| {
            let block = o.spec.reserves.get(kind)?;
            let (a, b) = block.range().ok()?;
            Some((o.spec.id.as_str(), block, a, b))
        })
        .collect();
    let (id, block, ..) = used.iter().find(|(_, _, a, b)| from <= *b && *a <= to)?;
    let free = used.iter().map(|(.., b)| b + 1).max()?;
    Some(format!(
        "{kind} {block} is reserved by {id}; the next free number is {free:0width$}",
        width = block.width()
    ))
}

fn review_problems(s: &Spec, others: &[&Other], out: &mut Vec<String>) {
    let Some(id) = &s.review_of else {
        out.push("`review_of` is required for a review".into());
        return;
    };
    match others.iter().find(|o| o.spec.id == *id && o.delivered) {
        None => out.push(format!("{id} has no delivered commit to review")),
        Some(o) if o.spec.to == s.to => out.push(format!(
            "{id} was built by {}; send its review to the other vendor",
            s.to.as_str()
        )),
        Some(_) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = "---
id: T-012
title: Export by month
to: codex
model: gpt-6.3-astra
effort: medium
base: main
paths: [\"server/export/**\"]
gates: [lint]
reserves: { migration: \"0108-0109\", error_code: 215 }
---

## 背景
why
## 必读
files
## 要做
things
## 不做
nothing else
## 验收
- passes
";

    fn config() -> Config {
        Config::parse(
            "[gates.lint]\nrun='true'\n[[owners]]\nname='backend'\nto='codex'\npaths=['server/**']",
        )
        .unwrap()
    }

    fn ticket(change: &[(&str, &str)]) -> Ticket {
        let text = change
            .iter()
            .fold(GOOD.to_string(), |t, (from, to)| t.replace(from, to));
        assert!(
            change.is_empty() || text != GOOD,
            "the change did not apply"
        );
        Ticket::parse(&text).unwrap()
    }

    fn other(change: &[(&str, &str)]) -> Other {
        Other {
            spec: ticket(change).spec,
            merged: false,
            cancelled: false,
            delivered: false,
        }
    }

    fn only_problem(t: &Ticket, others: &[Other]) -> String {
        let p = problems(t, &config(), others);
        assert_eq!(p.len(), 1, "{p:?}");
        p[0].clone()
    }

    #[test]
    fn a_complete_ticket_has_no_problems() {
        assert_eq!(problems(&ticket(&[]), &config(), &[]), Vec::<String>::new());
    }

    #[test]
    fn english_headings_work_too_and_code_blocks_do_not_end_a_section() {
        let t = ticket(&[
            ("## 背景", "## Background"),
            ("## 要做\nthings", "## Do\n```sh\n## not a heading\n```"),
        ]);
        assert_eq!(t.section(SECTIONS[0]), Some("why"));
        assert!(t.section(SECTIONS[2]).unwrap().contains("not a heading"));
        assert!(problems(&t, &config(), &[]).is_empty());
    }

    #[test]
    fn an_empty_section_is_named() {
        assert!(only_problem(&ticket(&[("- passes\n", "\n")]), &[]).contains("验收"));
    }

    #[test]
    fn codex_tickets_must_name_model_and_effort() {
        assert!(only_problem(&ticket(&[("effort: medium\n", "")]), &[]).contains("effort"));
    }

    #[test]
    fn a_claude_ticket_may_leave_the_model_to_the_app() {
        let to = |effort: &'static str| {
            let t = ticket(&[
                ("to: codex\nmodel: gpt-6.3-astra", "to: claude"),
                ("effort: medium\n", effort),
            ]);
            let mut c = config();
            c.owners.clear();
            problems(&t, &c, &[])
        };
        assert_eq!(to(""), Vec::<String>::new());
        assert_eq!(to("model:\neffort:\n"), Vec::<String>::new());
        assert_eq!(to("effort: xhigh\n"), Vec::<String>::new());
        assert!(to("effort: ultra\n")[0].contains("xhigh, max"));
    }

    #[test]
    fn a_chosen_model_changes_its_own_line_only() {
        let choice = |model: &str| Choice {
            model: Some(model.into()),
            effort: None,
        };
        let t = ticket(&[]).with(&choice("gpt-6-sol")).unwrap();
        assert_eq!(t.spec.model.as_deref(), Some("gpt-6-sol"));
        let line = "model: gpt-6.3-astra";
        assert_eq!(t.text, GOOD.replace(line, "model: \"gpt-6-sol\""));
        // Without such a line, and with one in the text below.
        let t = ticket(&[
            ("model: gpt-6.3-astra\n", ""),
            ("why", "x\n---\nmodel: here"),
        ]);
        let t = t.with(&choice("claude-opus-5-5[1m]")).unwrap();
        assert_eq!(t.spec.model.as_deref(), Some("claude-opus-5-5[1m]"));
        assert!(t.text.contains("\nmodel: here\n"), "{}", t.text);
    }

    #[test]
    fn a_gate_must_be_configured_and_present() {
        assert!(only_problem(&ticket(&[("[lint]", "[nope]")]), &[]).contains("nope"));
        assert!(only_problem(&ticket(&[("[lint]", "[]")]), &[]).contains("gate"));
    }

    #[test]
    fn paths_must_belong_to_an_owner_with_the_same_client() {
        let t = ticket(&[("server/export/**", "web/**")]);
        assert!(only_problem(&t, &[]).contains("web/**"));
        let t = ticket(&[("to: codex", "to: claude")]);
        assert!(only_problem(&t, &[]).contains("belongs to backend (codex)"));
    }

    #[test]
    fn paths_may_not_leave_the_project_or_reach_the_config() {
        for bad in ["../x/**", "/etc/**", "arcgentic.toml", "**", "server/"] {
            let t = ticket(&[("server/export/**", bad)]);
            let mut c = config();
            c.owners.clear();
            assert_eq!(problems(&t, &c, &[]).len(), 1, "{bad}");
        }
    }

    #[test]
    fn two_unfinished_tickets_may_not_touch_the_same_files() {
        let mut o = other(&[("T-012", "T-001"), ("0108-0109", "1-2"), ("215", "1")]);
        assert!(only_problem(&ticket(&[]), &[o.clone()]).contains("T-001"));
        o.merged = true;
        assert!(problems(&ticket(&[]), &config(), &[o]).is_empty());
    }

    #[test]
    fn a_reserved_block_stays_taken_after_the_merge_but_not_after_a_cancel() {
        let mut o = other(&[("T-012", "T-001"), ("0108-0109", "0109-0110"), ("215", "1")]);
        o.merged = true;
        let p = only_problem(&ticket(&[]), &[o.clone()]);
        assert!(
            p.contains("migration") && p.contains("T-001") && p.contains("0111"),
            "{p}"
        );
        o.cancelled = true;
        assert!(problems(&ticket(&[]), &config(), &[o]).is_empty());
    }

    #[test]
    fn dependencies_must_be_merged() {
        let t = ticket(&[("gates: [lint]", "gates: [lint]\ndepends_on: [T-001]")]);
        assert!(only_problem(&t, &[]).contains("T-001"));
        let mut o = other(&[("T-012", "T-001"), ("0108-0109", "1-2"), ("215", "1")]);
        o.merged = true;
        assert!(problems(&t, &config(), &[o]).is_empty());
    }

    #[test]
    fn a_review_needs_a_delivered_ticket_of_the_other_vendor() {
        let review = [
            ("T-012", "T-013"),
            ("to: codex", "to: claude\nkind: review\nreview_of: T-012"),
            ("base: main\n", ""),
            ("paths: [\"server/export/**\"]\n", ""),
            ("gates: [lint]\n", ""),
            (
                "reserves: { migration: \"0108-0109\", error_code: 215 }\n",
                "",
            ),
        ];
        let mut o = other(&[]);
        assert!(only_problem(&ticket(&review), &[o.clone()]).contains("T-012"));
        o.delivered = true;
        assert!(problems(&ticket(&review), &config(), &[o.clone()]).is_empty());
        o.spec.to = Client::Claude;
        assert!(only_problem(&ticket(&review), &[o]).contains("other vendor"));
    }

    #[test]
    fn unknown_front_matter_is_refused() {
        let text = GOOD.replace("gates:", "gate:");
        assert!(format!("{:#}", Ticket::parse(&text).unwrap_err()).contains("gate"));
        assert!(Ticket::parse("no front matter").is_err());
    }

    #[test]
    fn blocks_keep_their_width_and_must_ascend() {
        assert_eq!(Block::Text("0108-0109".into()).range().unwrap(), (108, 109));
        assert_eq!(Block::Number(7).range().unwrap(), (7, 7));
        assert!(Block::Text("9-3".into()).range().is_err());
        assert!(Block::Text("abc".into()).range().is_err());
    }

    #[test]
    fn ids_are_safe_to_use_as_file_and_branch_names() {
        assert!(valid_id("T-012") && valid_id("CDX-7"));
        for bad in ["T012", "T-", "-1", "T-1/..", "t 1", "T-1a"] {
            assert!(!valid_id(bad), "{bad}");
        }
    }

    #[test]
    fn a_draft_continues_the_numbering_and_asks_only_for_the_leads_decisions() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(next_id(&dir.path().join("none"), &[]).unwrap(), "T-001");
        std::fs::write(dir.path().join("a.md"), GOOD).unwrap();
        assert_eq!(next_id(dir.path(), &["T-9".into()]).unwrap(), "T-013");
        let mut c = config();
        c.lang = "zh".into();
        let text = draft(
            "T-013",
            "按月: \"导出\"",
            Client::Codex,
            "main",
            &c,
            &Body::default(),
            true,
        );
        let t = Ticket::parse(&text).unwrap();
        assert_eq!(t.spec.title, "按月: \"导出\"");
        let missing = problems(&t, &c, &[]).join("\n");
        assert!(text.contains("\ntype:\n"), "{text}");
        for want in ["背景", "验收", "`model`", "`effort`", "`paths`"] {
            assert!(missing.contains(want), "{want}: {missing}");
        }
        assert!(
            !missing.contains("gate") && !missing.contains("`base`"),
            "{missing}"
        );
    }

    #[test]
    fn find_goes_by_the_id_inside_the_file() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("T-012-export.md"), GOOD).unwrap();
        std::fs::write(dir.path().join("README.md"), "not a ticket").unwrap();
        assert_eq!(
            Ticket::find(dir.path(), "T-012").unwrap().1.spec.id,
            "T-012"
        );
        assert!(Ticket::find(dir.path(), "T-013").is_err());
        std::fs::write(dir.path().join("copy.md"), GOOD).unwrap();
        let err = Ticket::find(dir.path(), "T-012").unwrap_err().to_string();
        assert!(err.contains("copy.md"), "{err}");
    }
}
