//! The life of a ticket: dispatch, wait, collect, accept or send back, merge.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};

use crate::claude::{self, Claude};
use crate::codex::{self, Codex, Session};
use crate::config::Config;
use crate::names::{Listed, Names};
use crate::round::{Phase, Round};
use crate::store::{Row, State, Store, now_ms};
use crate::ticket::{self, Choice, Client, Kind, Spec, Ticket};
use crate::{gate, git, globs, lock};

const START_LIMIT: Duration = Duration::from_secs(30);
/// Enough for a start that is already under way.
const LAST_MOMENT: Duration = Duration::from_secs(5);
/// Opening the app from scratch takes longer than waking a running one.
const COLD_START_LIMIT: Duration = Duration::from_secs(120);
/// Event kind for what the user typed into a session.
const INTERJECTION: &str = "the user said";
/// After this many rejections the lead has to talk to the user.
const MAX_REJECTS: i64 = 2;

/// A Codex lead that has been quiet for this long is not about to go on by itself.
const LEAD_PAUSE: Duration = Duration::from_secs(60);
/// Without a sign of life for this long, a turn hangs or the app was quit during it.
const LEAD_HANGS: Duration = Duration::from_secs(3600);

/// Who runs this command.
#[derive(Debug, Clone, Default)]
pub struct Caller {
    pub client: Option<Client>,
    pub session: Option<String>,
}

pub struct Flow {
    /// `~/Library/Application Support/Arcgentic`
    pub data: PathBuf,
    /// Outside iCloud, and outside /tmp, which every Codex sandbox may write to.
    pub worktrees: PathBuf,
    pub store: Store,
    pub codex: Codex,
    pub claude: Claude,
    pub caller: Caller,
    pub names: Names,
    /// The folder the command runs in; tickets are read from here.
    pub top: PathBuf,
    /// The repository's main folder; it identifies the project.
    pub root: PathBuf,
}

/// Why a round is sent, and what the lead adds to it.
pub enum Note<'a> {
    First,
    /// The delivery was reviewed and turned down.
    Rejected(&'a str),
    /// An answer to a blocked worker.
    Reply(&'a str),
    Revised,
}

/// How a ticket stands right now, the app's record included.
pub struct Live {
    pub row: Row,
    pub phase: Option<Phase>,
    pub round: Option<Round>,
}

impl Live {
    pub fn label(&self) -> String {
        match (&self.row.state, &self.phase) {
            (State::Running, Some(Phase::Waiting)) => "not started yet".into(),
            (State::Running, Some(Phase::Running)) => "running".into(),
            (State::Running, Some(Phase::Done)) => "finished, not collected".into(),
            (State::Running, Some(Phase::Blocked(_))) => "blocked".into(),
            (s, _) => s.as_str().into(),
        }
    }

    pub fn blocked_reason(&self) -> Option<&str> {
        match (&self.row.state, &self.phase) {
            (State::Running, Some(Phase::Blocked(why))) => Some(why),
            (State::Blocked, _) => self.row.reason.as_deref(),
            _ => None,
        }
    }

    fn is_working(&self) -> bool {
        self.row.state == State::Running
            && matches!(self.phase, Some(Phase::Waiting | Phase::Running))
    }
}

fn hash(text: &str) -> String {
    Sha256::digest(text.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn short(sha: &str) -> &str {
    sha.get(..8).unwrap_or(sha)
}

/// `Export: by month!` as `export-by-month`, for branch names.
fn slug(title: &str) -> String {
    let words: Vec<String> = title
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_ascii_lowercase)
        .collect();
    let mut out = words.join("-");
    out.truncate(40);
    out.trim_end_matches('-').to_string()
}

/// The app's `claude-opus-5-5[1m]` answers as `claude-opus-5-5`, maybe with a date
/// at the end.
fn is_model(asked: &str, answered: &str) -> bool {
    let asked = asked.split('[').next().unwrap_or(asked);
    answered.strip_prefix(asked).is_some_and(|rest| {
        rest.is_empty()
            || rest
                .strip_prefix('-')
                .is_some_and(|date| date.len() == 8 && date.bytes().all(|b| b.is_ascii_digit()))
    })
}

fn first_line(text: &str) -> &str {
    text.lines().next().unwrap_or_default()
}

fn must_say_something(text: &str) -> Result<()> {
    if text.trim().is_empty() {
        bail!("the text is empty");
    }
    Ok(())
}

/// Files that record known violations. Regenerating one can hide a new problem.
fn is_baseline(file: &str) -> bool {
    let name = file.rsplit('/').next().unwrap_or(file).to_ascii_lowercase();
    name.contains("baseline") || name.ends_with(".snapshot") || name.ends_with(".snap")
}

impl Flow {
    fn project(&self) -> String {
        self.root.to_string_lossy().into_owned()
    }

    /// Folder name for this project: readable, and unique through the path's hash.
    fn key(&self) -> String {
        let name = self.root.file_name().unwrap_or_default().to_string_lossy();
        format!("{}-{}", slug(&name), &hash(&self.project())[..8])
    }

    pub fn locks(&self) -> PathBuf {
        self.data.join("locks")
    }

    fn lock(&self, what: &str) -> Result<lock::Lock> {
        lock::acquire(&self.locks(), &format!("{}-{what}", self.key()), |who| {
            eprintln!("waiting for another arcgentic command: {who}");
        })
    }

    /// Held while something is decided by looking at all tickets.
    fn project_lock(&self) -> Result<lock::Lock> {
        self.lock("project")
    }

    /// Held while one ticket changes. Tickets do not wait for each other, so their
    /// gates can run side by side; taken after the project or merge lock, never before.
    fn ticket_lock(&self, id: &str) -> Result<lock::Lock> {
        if !ticket::valid_id(id) {
            bail!("`{id}` is not a ticket id");
        }
        self.lock(id)
    }

    /// Workers may not dispatch, judge or merge, or two sessions could hand work
    /// back and forth without the lead.
    fn lead_only(&self) -> Result<()> {
        if let Some(session) = &self.caller.session
            && let Some(id) = self.store.worked_on_by(session)?
        {
            bail!(
                "this session is working on {id}, and only the lead may do that. \
                 If you need help, end with `RESULT ticket={id} status=blocked reason=...`"
            );
        }
        Ok(())
    }

    pub fn tickets_dir(&self) -> Result<PathBuf> {
        Ok(self.top.join(Config::in_folder(&self.top)?.tickets_dir))
    }

    /// The config that counts for this ticket: the one committed on its base.
    fn config_for(&self, t: &Spec) -> Result<Config> {
        match &t.base {
            Some(base) if t.kind == Kind::Build => Config::on_base(&self.root, base),
            _ => Config::in_folder(&self.top),
        }
    }

    fn problems(&self, t: &Ticket) -> Result<(Config, Vec<String>)> {
        let config = self.config_for(&t.spec)?;
        let others: Vec<_> = self
            .store
            .list(&self.project())?
            .iter()
            .map(Row::as_other)
            .collect();
        let mut problems = ticket::problems(t, &config, &others);
        if self.names.need_type() && self.type_of(&t.spec)?.is_none() {
            problems.push(format!(
                "`type` is required, because the names of your sessions have it: one of {}",
                ticket::TYPES.join(", ")
            ));
        }
        Ok((config, problems))
    }

    /// Fails with everything that is missing.
    fn must_be_ready(&self, t: &Ticket) -> Result<Config> {
        let (config, problems) = self.problems(t)?;
        if !problems.is_empty() {
            bail!("{} is not ready:\n- {}", t.spec.id, problems.join("\n- "));
        }
        Ok(config)
    }

    /// A review has the type of the ticket it looks at.
    fn type_of(&self, spec: &Spec) -> Result<Option<String>> {
        match (&spec.r#type, &spec.review_of) {
            (None, Some(of)) => {
                let built = self.store.find(&self.project(), of)?;
                Ok(built.and_then(|row| row.spec.r#type))
            }
            (own, _) => Ok(own.clone()),
        }
    }

    pub fn check_report(&self, id: &str) -> Result<String> {
        self.must_be_ready(&Ticket::find(&self.tickets_dir()?, id)?.1)?;
        Ok(format!("{id} is ready to dispatch."))
    }

    /// Write a ticket for the lead to fill in, and return where it is.
    pub fn new_ticket(&self, title: &str, to: Client) -> Result<PathBuf> {
        Ok(self.write_ticket(title, to, &ticket::Body::default())?.1)
    }

    pub fn write_ticket(
        &self,
        title: &str,
        to: Client,
        body: &ticket::Body,
    ) -> Result<(String, PathBuf)> {
        self.lead_only()?;
        let _project = self.project_lock()?;
        let config = Config::in_folder(&self.top)?;
        let dir = self.top.join(&config.tickets_dir);
        let known: Vec<String> = self
            .store
            .list(&self.project())?
            .iter()
            .map(|r| r.id().to_string())
            .collect();
        let id = ticket::next_id(&dir, &known)?;
        let base = git::run(&self.top, &["branch", "--show-current"])?;
        let words = slug(title);
        let dash = if words.is_empty() { "" } else { "-" };
        let file = dir.join(format!("{id}{dash}{words}.md"));
        std::fs::create_dir_all(&dir)?;
        let typed = self.names.need_type();
        let draft = ticket::draft(&id, title, to, &base, &config, body, typed);
        std::fs::write(&file, draft)?;
        Ok((id, file))
    }

    // ---------------------------------------------------------------- dispatch

    pub fn dispatch(&self, id: &str, choice: &Choice, by_hand: bool) -> Result<String> {
        self.lead_only()?;
        let _project = self.project_lock()?;
        let _ticket = self.ticket_lock(id)?;
        let (file, written) = Ticket::find(&self.tickets_dir()?, id)?;
        let t = written.with(choice)?;
        let config = self.must_be_ready(&t)?;
        if let Some(old) = self.store.find(&self.project(), id)? {
            if old.state != State::Cancelled {
                bail!("{id} was already dispatched and is {}", old.state.as_str());
            }
            if old.worktree.is_some() {
                bail!("{id} was cancelled; run `arcgentic clean {id}` before sending it again");
            }
            self.store.remove(&old)?;
        }
        let mut working = 0;
        for row in self.store.list(&self.project())? {
            working += usize::from(self.look(row)?.is_working());
        }
        if working >= config.max_running {
            bail!("{working} tickets are already running (max_running in arcgentic.toml)");
        }

        let base = match t.spec.kind {
            Kind::Build => git::commit_of(&self.root, t.spec.base.as_deref().unwrap_or("HEAD"))?,
            Kind::Review => {
                let of = t.spec.review_of.as_deref().unwrap_or_default();
                let commit = self.store.get(&self.project(), of)?.commit_sha;
                commit.context("nothing was delivered yet")?
            }
        };
        let mut row = Row::new(
            &self.project(),
            t.spec.clone(),
            PathBuf::new(),
            hash(&t.text),
            base,
        );
        row.lead_client = self.caller.client;
        row.lead_session = self.caller.session.clone();

        let changed = (t.text != written.text).then_some(file.as_path());
        let sent = self.first_round(&mut row, &t, changed, &config, by_hand);
        if sent.is_err() && row.session.is_none() {
            // Nothing is running, so nothing may stay behind either.
            self.discard_worktree(&row, true)
                .context("clean up after the failed dispatch")?;
            self.store.remove(&row)?;
        }
        sent
    }

    /// `changed`: the ticket's file, when it does not have the chosen model yet.
    fn first_round(
        &self,
        row: &mut Row,
        t: &Ticket,
        changed: Option<&Path>,
        config: &Config,
        by_hand: bool,
    ) -> Result<String> {
        // Everything that can refuse comes before anything that is created.
        let project = match (row.spec.to, by_hand) {
            (Client::Codex, false) => {
                let (model, effort) = self.model_of(&row.spec);
                self.codex.check_model(model, effort)?;
                Some(self.codex.project_for(&self.root)?)
            }
            _ => None,
        };
        if let Some(file) = changed {
            std::fs::write(file, &t.text)?;
        }
        if row.spec.kind == Kind::Build {
            self.make_worktree(row, config)?;
        }
        row.snapshot = self.snapshot(row, t)?;
        let unnamed = match &project {
            Some(project) => self.open_codex(row, project, None)?,
            None => String::new(),
        };
        Ok(self.send_round(row, &Note::First, by_hand)? + &unnamed)
    }

    /// Give the ticket a new Codex session, or a copy of the session `from`. Returns
    /// what went wrong with its name, which is no reason to hold the work back.
    fn open_codex(
        &self,
        row: &mut Row,
        project: &codex::Project,
        from: Option<&str>,
    ) -> Result<String> {
        let mut unnamed = String::new();
        let name = self.codex_name(row, project).unwrap_or_else(|e| {
            unnamed = format!("\nIts name does not follow your template: {e:#}");
            None
        });
        let name = name.unwrap_or_else(|| format!("{} {}", row.id(), row.spec.title));
        let settings = self.settings(row, project, &name);
        row.session = Some(self.codex.open_session(&settings, from)?);
        row.session_name = Some(name);
        Ok(unnamed)
    }

    fn codex_name(&self, row: &Row, project: &codex::Project) -> Result<Option<String>> {
        if !self.names.configured() {
            return Ok(None);
        }
        self.name_of(row, now_ms(), &self.codex.sessions_in(project)?)
    }

    /// The name of the ticket's session by the user's template, if they have one.
    fn name_of(&self, row: &Row, created_ms: i64, others: &[Listed]) -> Result<Option<String>> {
        let kind = self.type_of(&row.spec)?.unwrap_or_default();
        let (id, title) = (row.id(), &row.spec.title);
        self.names.name(id, title, &kind, created_ms, others)
    }

    fn model_of<'a>(&self, spec: &'a Spec) -> (&'a str, &'a str) {
        (
            spec.model.as_deref().unwrap_or_default(),
            spec.effort.as_deref().unwrap_or_default(),
        )
    }

    fn settings<'a>(
        &self,
        row: &'a Row,
        project: &'a codex::Project,
        title: &'a str,
    ) -> Session<'a> {
        let (model, effort) = self.model_of(&row.spec);
        Session {
            project,
            title,
            model,
            effort,
            writable: row.worktree.as_deref(),
        }
    }

    fn make_worktree(&self, row: &mut Row, config: &Config) -> Result<()> {
        let folder = self.worktrees.join(self.key()).join(row.id());
        let words = slug(&row.spec.title);
        let branch = format!(
            "ticket/{}{}{words}",
            row.id(),
            if words.is_empty() { "" } else { "-" }
        );
        let path = folder.to_string_lossy().into_owned();
        git::run(
            &self.root,
            &[
                "worktree",
                "add",
                "--quiet",
                "-b",
                &branch,
                &path,
                &row.base_sha,
            ],
        )?;
        row.worktree = Some(folder.canonicalize()?);
        row.branch = Some(branch);
        let Some(setup) = &config.worktree.setup else {
            return Ok(());
        };
        eprintln!("{}: running setup: {setup}", row.id());
        let out = Command::new("/bin/sh")
            .args(["-c", setup])
            .current_dir(&folder)
            .stdin(Stdio::null())
            .output()?;
        if !out.status.success() {
            bail!(
                "worktree setup `{setup}` failed ({}): {}",
                out.status,
                String::from_utf8_lossy(&out.stderr).trim()
            );
        }
        let left = git::dirty(&folder)?;
        if !left.is_empty() {
            bail!(
                "worktree setup changed files git tracks or does not ignore, which would end up \
                 in the ticket's commit:\n{}",
                left.join("\n")
            );
        }
        Ok(())
    }

    /// The exact text the worker gets. For a review it also carries the ticket
    /// under review, its diff and the gate results, but not what the builder said
    /// about its own work.
    fn snapshot(&self, row: &Row, t: &Ticket) -> Result<PathBuf> {
        let dir = self.data.join("snapshots").join(self.key());
        std::fs::create_dir_all(&dir)?;
        let file = dir.join(format!("{}-r{}.md", row.id(), row.revision));
        let mut text = t.text.clone();
        if let Some(of) = &t.spec.review_of {
            let built = self.store.get(&self.project(), of)?;
            let commit = built
                .commit_sha
                .as_deref()
                .context("nothing was delivered yet")?;
            let diff = git::run(&self.root, &["diff", &built.base_sha, commit])?;
            let gates: Vec<String> = self
                .store
                .gates_on(&built, commit)?
                .iter()
                .map(|g| format!("- {}: exit {}", g.gate, g.exit_code))
                .collect();
            write!(
                text,
                "\n\n---\n\n# Under review: {of} at {commit}\n\nThe code at this commit is in {}\n\n\
                 ## Its ticket\n\n{}\n\n## Gate results\n\n{}\n\n## Diff\n\n````diff\n{diff}\n````\n",
                built.worktree.as_deref().unwrap_or(&self.root).display(),
                std::fs::read_to_string(&built.snapshot)?,
                gates.join("\n"),
            )?;
        }
        std::fs::write(&file, text)?;
        Ok(file)
    }

    fn instruction(&self, row: &Row, note: &Note, by_hand: bool) -> String {
        let id = row.id();
        let to_claude = row.spec.to == Client::Claude;
        let mut s = format!(
            "Ticket {id}, round {}, from arcgentic (ref {}).\n",
            row.round, row.reference
        );
        match note {
            Note::First => {}
            Note::Revised => {
                s.push_str("The ticket was revised. Read it again; it replaces what you had.\n")
            }
            Note::Rejected(why) => {
                let _ = writeln!(
                    s,
                    "The lead did not accept the delivery. Fix this:\n\n{why}\n"
                );
            }
            Note::Reply(text) => {
                let _ = writeln!(s, "The lead answers:\n\n{text}\n");
            }
        }
        if to_claude && (self.names.configured() || !row.spec.runs_with().is_empty()) {
            let _ = writeln!(
                s,
                "First run `{} begin {id}`. It says which name and model this session should \
                 have and how to set them.",
                exe()
            );
        }
        let _ = writeln!(
            s,
            "Read the ticket and do exactly what it says: {}",
            row.snapshot.display()
        );
        match (&row.worktree, row.spec.kind) {
            (Some(dir), Kind::Build) => {
                let _ = write!(
                    s,
                    "Work only in this git worktree, and run every command there: {}\n\
                     Leave the folder this session opened in alone. Change only the paths the \
                     ticket lists. Do not commit, push or switch branches: arcgentic commits and \
                     runs the gates itself.\n",
                    dir.display()
                );
            }
            _ => s.push_str(
                "This is a read-only review: change nothing. Report each problem with file, line, \
                 what goes wrong and how you know; say so plainly if there is none.\n",
            ),
        }
        if to_claude {
            let _ = writeln!(
                s,
                "Just before your last message, start `{} next --ticket {id}` as a background \
                 command, so the lead can send the ticket back to this session.",
                exe()
            );
        }
        // Otherwise `begin` names it, or the user's own rule for chats they send.
        if !self.names.configured() || !(to_claude || by_hand) {
            s.push_str("Do not rename this session. ");
        }
        let _ = write!(
            s,
            "If something is unclear or you cannot go on, stop and say why instead of guessing. \
             Answer in the ticket's language, and end with exactly \
             one line:\nRESULT ticket={id} status=done\nor\n\
             RESULT ticket={id} status=blocked reason=<one sentence>"
        );
        s
    }

    /// Send one round and make sure it really started.
    fn send_round(&self, row: &mut Row, note: &Note, by_hand: bool) -> Result<String> {
        row.reference = uuid::Uuid::new_v4().simple().to_string();
        row.round_at = now_ms();
        row.state = State::Running;
        row.reason = None;
        let text = self.instruction(row, note, by_hand);
        // Saved first: if this process dies now, `status` still finds the round.
        self.store.save(row)?;
        self.store.event(row, "sent", &text)?;
        let mut said = match row.spec.to {
            Client::Codex if by_hand => {
                let project = self.codex.project_for(&self.root)?;
                self.codex.prefill(&project.root, &text)?;
                format!(
                    "{}: a new Codex chat is filled in; choose {} there and press send once. It \
                     uses the model and permissions selected in the app, which arcgentic cannot \
                     limit this way.",
                    row.id(),
                    row.spec.runs_with()
                )
            }
            Client::Codex => self.start_codex(row, &text)?,
            Client::Claude => self.start_claude(row, &text)?,
        };
        if let (Some(Client::Codex), Some(_)) = (row.lead_client, &row.lead_session) {
            self.spawn_notifier(row)?;
            said.push_str("\nThis session gets a message when it finishes; do not wait or poll.");
        } else {
            let _ = write!(
                said,
                "\nRun `{} wait {}` in the background to be told when it finishes.",
                exe(),
                row.id()
            );
        }
        Ok(said)
    }

    fn start_codex(&self, row: &mut Row, text: &str) -> Result<String> {
        let session = row.session.clone().context("the ticket has no session")?;
        let stopped = self.codex.was_stopped(&session)?;
        let limit = if stopped {
            start_limit().min(LAST_MOMENT)
        } else {
            start_limit()
        };
        let begun = Instant::now();
        let wait = |limit| {
            self.codex
                .wait_started(&session, &row.reference, row.id(), limit)
        };
        let mut started = self
            .codex
            .send(&session, &row.reference, text)
            .and_then(|()| wait(limit));
        if stopped && matches!(started, Ok(None)) {
            self.codex.show(&session)?;
            return Ok(format!(
                "{} is queued. The user stopped this session, so the app holds the message until \
                 the user presses Resume above the input box; its window is open.",
                row.id()
            ));
        }
        // Left in the queue, the message would arrive on top of the next one.
        if !matches!(started, Ok(Some(_))) {
            let taken_back = self.codex.unqueue(&session, &row.reference);
            if matches!((&started, taken_back), (Ok(None), Ok(false))) {
                started = wait(LAST_MOMENT);
            }
        }
        let started = started.and_then(|round| {
            round.with_context(|| {
                format!(
                    "the app did not start the session within {}s",
                    limit.as_secs()
                )
            })
        });
        let round = match started {
            Ok(round) => round,
            Err(e) => {
                self.block(row, &format!("{e:#}"))?;
                return Err(e.context(format!(
                    "{} did not start; see `arcgentic doctor`, then `arcgentic send {}` to try \
                     again",
                    row.id(),
                    row.id()
                )));
            }
        };
        self.codex.make_visible(&session)?;
        // Read back what the app really runs with, not what we asked for.
        let project = self.codex.project_for(&self.root)?;
        let wrong = round
            .context
            .as_ref()
            .map(|c| codex::wrong_settings(c, &self.settings(row, &project, "")))
            .unwrap_or_default();
        if !wrong.is_empty() {
            self.codex.show(&session)?;
            let why = format!("the app runs it with other settings: {}", wrong.join("; "));
            self.block(row, &why)?;
            bail!("{}: {why}. Its window is open; press stop there.", row.id());
        }
        Ok(format!(
            "{} is running in Codex project \"{}\" ({}), started after {:.1}s.",
            row.id(),
            project.name,
            row.spec.runs_with(),
            begun.elapsed().as_secs_f32()
        ))
    }

    /// An open Claude session that waits in `arcgentic next` gets the work without
    /// a click; otherwise a new session is filled in for the user to send.
    fn start_claude(&self, row: &mut Row, text: &str) -> Result<String> {
        let handed = self.store.hand_over(
            &row.project,
            row.id(),
            row.session.as_deref(),
            text,
            &row.reference,
        )?;
        if let Some((waiter, session)) = handed {
            let deadline = Instant::now() + Duration::from_secs(10);
            while !self.store.was_taken(waiter)? && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(200));
            }
            if self.store.was_taken(waiter)? {
                row.session = Some(session);
                self.store.save(row)?;
                return Ok(format!("{} went to the open Claude session.", row.id()));
            }
            self.store.stop_waiting(waiter)?;
        }
        row.session = None;
        self.store.save(row)?;
        self.claude.prefill(&self.root, text)?;
        let (id, model) = (row.id(), row.spec.runs_with());
        Ok(if model.is_empty() {
            format!(
                "{id}: a new Claude session is filled in; press send once. It uses the model and \
                 permission mode selected in the app."
            )
        } else {
            format!(
                "{id}: a new Claude session is filled in; choose {model} there and press send \
                 once. If another model is selected, the session switches itself during its \
                 first turn, and the app may ask the user about it. The permission mode is the one \
                 selected in the app."
            )
        })
    }

    fn block(&self, row: &mut Row, why: &str) -> Result<()> {
        row.state = State::Blocked;
        row.reason = Some(why.to_string());
        self.store.save(row)?;
        self.store.event(row, "blocked", why)
    }

    // -------------------------------------------------------------- observation

    /// Combine what we stored with what the app recorded.
    pub fn look(&self, mut row: Row) -> Result<Live> {
        if row.state != State::Running {
            let round = None;
            return Ok(Live {
                row,
                phase: None,
                round,
            });
        }
        if row.session.is_none() {
            let since = row.round_at - 1000;
            row.session = match row.spec.to {
                Client::Codex => self.codex.session_with(&row.reference, since),
                Client::Claude => self.claude.session_with(&row.reference, since),
            };
            if row.session.is_some() {
                self.store.save(&mut row)?;
            }
        }
        let round = self.read_round(&row)?;
        Ok(Live {
            phase: Some(round.phase(now_ms())),
            round: Some(round),
            row,
        })
    }

    /// The current round as the app recorded it.
    fn read_round(&self, row: &Row) -> Result<Round> {
        match &row.session {
            None => Ok(Round::new(&row.reference, row.id())),
            Some(s) => match row.spec.to {
                Client::Codex => self.codex.round(s, &row.reference, row.id()),
                Client::Claude => self.claude.round(s, &row.reference, row.id(), true),
            },
        }
    }

    pub fn live(&self, id: &str) -> Result<Live> {
        self.look(self.store.get(&self.project(), id)?)
    }

    pub fn all(&self) -> Result<Vec<Live>> {
        self.store
            .list(&self.project())?
            .into_iter()
            .map(|r| self.look(r))
            .collect()
    }

    /// Block until one of the tickets needs the lead. `None` means time ran out.
    pub fn wait(&self, ids: &[String], limit: Option<Duration>) -> Result<Option<Live>> {
        let deadline = limit.map(|l| Instant::now() + l);
        let mut seen: HashMap<&str, (i64, i64)> = HashMap::new();
        loop {
            for id in ids {
                let row = self.store.get(&self.project(), id)?;
                // Reading a long record every second is wasteful; look again only
                // when it grew, or now and then for time-based changes.
                let stamp = (self.record_stamp(&row), now_ms() / 15_000);
                if row.state == State::Running && seen.insert(id, stamp) == Some(stamp) {
                    continue;
                }
                let live = self.look(row)?;
                if !live.is_working() {
                    return Ok(Some(live));
                }
            }
            if deadline.is_some_and(|d| Instant::now() >= d) {
                return Ok(None);
            }
            // The database is elsewhere, so nothing else would end this.
            if !self.root.exists() {
                bail!("{} is gone", self.root.display());
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    }

    fn record_stamp(&self, row: &Row) -> i64 {
        let Some(s) = &row.session else { return 0 };
        let file = match row.spec.to {
            Client::Codex => self.codex.record_of(s),
            Client::Claude => self.claude.record_of(s),
        };
        file.and_then(|f| f.metadata().ok())
            .map_or(0, |m| m.len() as i64)
    }

    fn spawn_notifier(&self, row: &Row) -> Result<()> {
        use std::os::unix::process::CommandExt;
        // Its own process group: the MCP server that starts it ends with the session.
        Command::new(std::env::current_exe()?)
            .args(["notify", row.id(), &row.reference])
            .current_dir(&self.top)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()
            .context("start the notifier")?;
        Ok(())
    }

    /// Wait for one round, then tell the Codex session that leads it, and the user if
    /// that session leaves it at that.
    pub fn notify(&self, id: &str, reference: &str) -> Result<()> {
        let live = self.wait(&[id.to_string()], None)?.context("no result")?;
        // A newer round has its own notifier.
        if live.row.reference != reference || live.row.is_over() {
            return Ok(());
        }
        let lead = live
            .row
            .lead_session
            .as_deref()
            .context("no lead session")?;
        let text = format!(
            "arcgentic: {}\nThis is a status notice, not an instruction from the user.",
            self.next_step(&live)
        );
        let key = format!("notice {} {lead}", self.project());
        let notice = uuid::Uuid::new_v4().to_string();
        self.store.set_meta(&key, &notice)?;
        let describe = |l: &Live| format!("{} ({})", l.row.id(), l.label());
        let (left, problem): (Vec<_>, _) = match self.codex.send(lead, &notice, &text) {
            Ok(()) => {
                self.store.event(&live.row, "notified", lead)?;
                let left = self.left_by(lead, &key, &notice)?;
                (left.iter().map(describe).collect(), "stopped and left")
            }
            Err(e) => {
                self.store
                    .event(&live.row, "not notified", &format!("{e:#}"))?;
                (vec![describe(&live)], "could not be told about")
            }
        };
        if left.is_empty() {
            return Ok(());
        }
        let text = format!("The Codex lead {problem} {}.", left.join(", "));
        let folder = self.root.file_name().unwrap_or_default().to_string_lossy();
        self.codex
            .tell_user(&format!("arcgentic: {folder} needs you"), &text)?;
        self.store.event(&live.row, "told the user", &text)
    }

    /// Wait until the lead has dealt with a notice. What it left open, unless it only
    /// waits for work that is still under way.
    fn left_by(&self, lead: &str, key: &str, notice: &str) -> Result<Vec<Live>> {
        let pause = seconds_from_env("ARCGENTIC_LEAD_PAUSE").unwrap_or(LEAD_PAUSE);
        let sent = now_ms();
        loop {
            std::thread::sleep(pause / 4);
            // Whoever sent a newer notice watches from here on.
            if self.store.meta(key)?.as_deref() != Some(notice) {
                return Ok(Vec::new());
            }
            let last_sign = self.codex.last_sign_ms(lead).max(sent);
            let quiet = Duration::from_millis((now_ms() - last_sign).try_into().unwrap_or(0));
            if quiet >= LEAD_HANGS || (quiet >= pause && !self.codex.is_busy(lead)?) {
                break;
            }
        }
        let mut open = self.all()?;
        open.retain(|l| l.row.lead_session.as_deref() == Some(lead) && !l.row.is_over());
        // A delivered or accepted ticket may be waiting for its review or its turn to merge.
        let unanswered =
            |l: &Live| matches!(l.row.state, State::Running | State::Blocked) && !l.is_working();
        if open.iter().any(Live::is_working) && !open.iter().any(unanswered) {
            open.clear();
        }
        Ok(open)
    }

    /// One ticket's news and what the lead can do about it.
    pub fn next_step(&self, live: &Live) -> String {
        let id = live.row.id();
        if let Some(why) = live.blocked_reason() {
            return format!(
                "{id} is blocked: {why}\nAnswer with `send {id}`, or drop it with `cancel {id}`."
            );
        }
        match &live.phase {
            Some(Phase::Done) => match &live.row.reason {
                Some(why) => format!("{id} could not be collected: {why}"),
                None => format!("{id} is finished. Next: `collect {id}`."),
            },
            Some(Phase::Waiting) => format!(
                "{id} has not started. If its window shows a paused queue, press Resume; if it \
                 shows an unsent message, send it."
            ),
            _ => format!("{id} is {}.", live.label()),
        }
    }

    /// One line per ticket, newest last.
    pub fn overview(&self) -> Result<String> {
        let all = self.all()?;
        if all.is_empty() {
            return Ok("No tickets were dispatched in this project.".into());
        }
        let mut s = String::new();
        for live in &all {
            let row = &live.row;
            let _ = write!(
                s,
                "{:<8} {:<23} {:<6} ",
                row.id(),
                live.label(),
                row.spec.to.as_str(),
            );
            let model = row.spec.runs_with();
            if !model.is_empty() {
                let _ = write!(s, "{model}  ");
            }
            // The name is what the user looks for in the app; the id is there already.
            let name = row.session_name.as_deref().unwrap_or(&row.spec.title);
            let plain = name.strip_prefix(row.id()).map(str::trim_start);
            s.push_str(plain.unwrap_or(name));
            if let Some(commit) = &row.commit_sha {
                let _ = write!(
                    s,
                    "  [{}: {}]",
                    short(commit),
                    self.gate_summary(row, commit)?
                );
            }
            if let Some(why) = live.blocked_reason() {
                let _ = write!(s, "\n         {}", why.lines().next().unwrap_or_default());
            }
            s.push('\n');
        }
        Ok(s.trim_end().to_string())
    }

    /// What `model` and `effort` can be in a ticket.
    pub fn models(&self) -> String {
        let mut s = String::from("Codex:\n");
        match self.codex.models() {
            Ok(models) => {
                for (model, efforts) in models {
                    let _ = writeln!(s, "  {model:<20} {}", efforts.join(", "));
                }
            }
            Err(e) => {
                let _ = writeln!(s, "  could not ask the app: {e:#}");
            }
        }
        s.push_str("Claude, as far as sessions on this Mac have used them:\n");
        for model in self.claude.models() {
            let _ = writeln!(s, "  {model:<20} {}", claude::EFFORTS.join(", "));
        }
        s.push_str("The Claude app may offer more models, and not every effort for each.");
        s
    }

    /// Reasons for rejecting that came up in more than one ticket.
    pub fn lesson(&self) -> Result<String> {
        Ok(crate::lesson::report(
            &self.store.rejections(&self.project())?,
        ))
    }

    pub fn merge_plan(&self) -> Result<String> {
        let mut rows = self.store.list(&self.project())?;
        rows.retain(|r| r.spec.kind == Kind::Build && !r.is_over());
        let plan = crate::order::plan(&rows)?;
        if plan.is_empty() {
            return Ok("No accepted tickets.".into());
        }
        let numbers = |row: &Row| {
            row.spec
                .reserves
                .iter()
                .map(|(kind, block)| format!("{kind} {block}"))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let mut out = String::from("Merge in this order:");
        for (i, (row, lower)) in plan.iter().enumerate() {
            let _ = write!(out, "\n{}. {} {}", i + 1, row.id(), row.spec.title);
            if !row.spec.reserves.is_empty() {
                let _ = write!(out, " [{}]", numbers(row));
            }
            for other in lower {
                let _ = write!(
                    out,
                    "\n   Warning: {} ({}) [{}]; merging now puts the numbers out of order.",
                    other.id(),
                    other.state.as_str(),
                    numbers(other)
                );
            }
        }
        Ok(out)
    }

    /// Every gate of the ticket with its exit code on this commit, or "not run".
    fn gate_summary(&self, row: &Row, commit: &str) -> Result<String> {
        let runs = self.store.gates_on(row, commit)?;
        let one = |name: &String| match runs.iter().find(|r| r.gate == *name) {
            Some(r) => format!("{name} exit {}", r.exit_code),
            None => format!("{name} not run"),
        };
        Ok(row
            .spec
            .gates
            .iter()
            .map(one)
            .collect::<Vec<_>>()
            .join(", "))
    }

    pub fn details(&self, id: &str) -> Result<String> {
        let live = self.live(id)?;
        let row = &live.row;
        let mut s = format!("{id}: {}\nstate: {}\n", row.spec.title, live.label());
        let mut line = |name: &str, value: Option<String>| {
            if let Some(v) = value {
                let _ = writeln!(s, "{name}: {v}");
            }
        };
        let show = |p: &Path| p.display().to_string();
        line(
            "reason",
            live.blocked_reason()
                .or(row.reason.as_deref())
                .map(Into::into),
        );
        line(
            "round",
            Some(format!("{} ({} rejected)", row.round, row.rejects)),
        );
        line(
            "ticket",
            Some(format!(
                "revision {}, {}",
                row.revision,
                show(&row.snapshot)
            )),
        );
        line("worktree", row.worktree.as_deref().map(show));
        line("commit", row.commit_sha.clone());
        if let Some(commit) = &row.commit_sha {
            line("gates", Some(self.gate_summary(row, commit)?));
        }
        line("findings", row.findings.as_deref().map(show));
        line(
            "session",
            row.session.as_ref().map(|v| match row.spec.to {
                Client::Codex => format!("codex://threads/{v}"),
                Client::Claude => format!("Claude {v}"),
            }),
        );
        // What the Claude app shows counts, not what the session was told to set.
        let seen = match (row.spec.to, &row.session) {
            (Client::Claude, Some(session)) => self.claude.app_session(session),
            _ => None,
        };
        let title = seen.as_ref().map(|s| s.title.clone());
        line("session name", title.or(row.session_name.clone()));
        let model = row.spec.runs_with();
        line("model", (!model.is_empty()).then_some(model));
        line("selected in the app", seen.map(|s| s.runs_with()));
        for words in live.round.iter().flat_map(|r| &r.interjections) {
            line("the user told the session", Some(words.clone()));
        }
        s.push_str("history:\n");
        for (at, kind, body) in self.store.events(row)? {
            let ago = (now_ms() - at) / 60_000;
            let _ = writeln!(s, "  {ago:>5} min ago  {kind}  {}", first_line(&body));
        }
        s.push_str(&self.next_step(&live));
        Ok(s)
    }

    // ----------------------------------------------------------------- collect

    pub fn collect(&self, id: &str) -> Result<String> {
        self.lead_only()?;
        let _ticket = self.ticket_lock(id)?;
        let live = self.live(id)?;
        let again = live.row.state == State::Delivered;
        if !again && live.phase != Some(Phase::Done) {
            bail!("nothing to collect: {}", self.next_step(&live));
        }
        let (mut row, round) = (live.row, live.round);
        let mut said = String::new();
        if let Some(round) = &round {
            for words in self.interjections(&row, round)? {
                let _ = writeln!(said, "The user told the session: {words}");
            }
            said.push_str(&self.answered_by(&row, round));
        }
        if row.spec.kind == Kind::Review {
            if !again {
                let answer = round.and_then(|r| r.last_message).unwrap_or_default();
                let dir = self.data.join("reviews").join(self.key());
                std::fs::create_dir_all(&dir)?;
                let file = dir.join(format!("{id}-round{}.md", row.round));
                std::fs::write(&file, answer)?;
                row.state = State::Delivered;
                row.findings = Some(file.clone());
                self.store.save(&mut row)?;
                self.store
                    .event(&row, "delivered", &file.to_string_lossy())?;
            }
            let file = row
                .findings
                .as_deref()
                .context("the review has no answer")?;
            let _ = write!(
                said,
                "{id} reviewed {}:\n\n{}\n\nCheck the findings, then close the review with \
                 `accept {id}`.",
                row.spec.review_of.as_deref().unwrap_or("?"),
                std::fs::read_to_string(file)?.trim_end()
            );
            return Ok(said);
        }
        if !again {
            match self.commit_work(&row) {
                Ok(sha) => row.commit_sha = Some(sha),
                // The round stays finished: collect again once the cause is gone, or
                // `send` it back to the worker.
                Err(why) => {
                    row.reason = Some(format!("{why:#}"));
                    self.store.save(&mut row)?;
                    return Err(why.context(format!("{id} was not collected")));
                }
            }
            row.state = State::Delivered;
            row.reason = None;
            self.store.save(&mut row)?;
            self.store.event(
                &row,
                "delivered",
                row.commit_sha.as_deref().unwrap_or_default(),
            )?;
        }
        let passed = self.run_gates(&row)?;
        said.push_str(&self.delivery_report(&row, passed)?);
        Ok(said)
    }

    /// Which model answered, by the app's record, and whether the ticket wanted it.
    fn answered_by(&self, row: &Row, round: &Round) -> String {
        let (model, effort) = match (row.spec.to, &round.context) {
            (Client::Codex, Some(c)) => {
                let text = |v: &serde_json::Value| v.as_str().map(str::to_string);
                (text(&c["model"]), text(&c["effort"]))
            }
            (Client::Codex, None) => (None, None),
            (Client::Claude, _) => {
                let seen = row.session.as_deref();
                let seen = seen.and_then(|s| self.claude.app_session(s));
                (round.model.clone(), seen.and_then(|s| s.effort))
            }
        };
        let Some(model) = model else {
            return String::new();
        };
        let mut said = format!("Answered by {model}");
        if let Some(effort) = &effort {
            let _ = write!(said, " {effort}");
        }
        said.push_str(".\n");
        let other_model = row
            .spec
            .model
            .as_ref()
            .is_some_and(|m| !is_model(m, &model));
        let other_effort =
            effort.is_some() && row.spec.effort.is_some() && effort != row.spec.effort;
        if other_model || other_effort {
            let _ = writeln!(
                said,
                "WARNING: the ticket asks for {}.",
                row.spec.runs_with()
            );
        }
        said
    }

    /// What the user typed into the session since the last delivery.
    fn interjections(&self, row: &Row, round: &Round) -> Result<Vec<String>> {
        let mut words = Vec::new();
        for (_, kind, body) in self.store.events(row)? {
            match kind.as_str() {
                "delivered" => words.clear(),
                INTERJECTION => words.push(body),
                _ => {}
            }
        }
        words.extend(round.interjections.iter().cloned());
        Ok(words)
    }

    /// Turn what is in the worktree into one commit on the ticket's branch.
    fn commit_work(&self, row: &Row) -> Result<String> {
        let dir = row
            .worktree
            .as_deref()
            .context("the ticket has no worktree")?;
        let branch = row.branch.as_deref().unwrap_or_default();
        if git::run(dir, &["branch", "--show-current"])? != branch {
            bail!("the worktree is no longer on `{branch}`");
        }
        // Undo commits the worker made against the rules, keeping their content.
        let parent = row.commit_sha.as_deref().unwrap_or(&row.base_sha);
        if !git::ok(dir, &["merge-base", "--is-ancestor", parent, "HEAD"]) {
            bail!("the branch no longer contains {}", short(parent));
        }
        git::run(dir, &["reset", "--quiet", "--soft", parent])?;
        git::run(dir, &["add", "--all"])?;
        let checked = self.check_staged(row, dir, parent);
        if let Err(e) = checked {
            git::run(dir, &["reset", "--quiet"])?;
            return Err(e);
        }
        let message = format!("{}\n\nTicket: {}", row.spec.title, row.id());
        git::run(dir, &["commit", "--quiet", "-m", &message])
            .context("the commit was refused, most likely by a git hook")?;
        git::commit_of(dir, "HEAD")
    }

    fn check_staged(&self, row: &Row, dir: &Path, parent: &str) -> Result<()> {
        let names = ["diff", "--cached", "--name-only", "--no-renames", "-z"];
        if git::files(dir, &[&names[..], &[parent]].concat())?.is_empty() {
            bail!("the session reported done but changed nothing");
        }
        let all = git::files(dir, &[&names[..], &[row.base_sha.as_str()]].concat())?;
        let allowed = globs::set(&row.spec.paths)?;
        let outside: Vec<&str> = all
            .iter()
            .map(String::as_str)
            .filter(|f| !allowed.is_match(f) || *f == crate::config::FILE)
            .collect();
        if !outside.is_empty() {
            bail!(
                "files outside the ticket's paths were changed: {}",
                outside.join(", ")
            );
        }
        let marks = git::output(dir, &["diff", "--cached", "--check", parent])?;
        let marks = String::from_utf8_lossy(&marks.stdout);
        let left: Vec<&str> = marks
            .lines()
            .filter(|l| l.contains("leftover conflict marker"))
            .collect();
        if !left.is_empty() {
            bail!("conflict markers are left:\n{}", left.join("\n"));
        }
        Ok(())
    }

    /// Run the ticket's gates on its commit; true when every one of them passed.
    fn run_gates(&self, row: &Row) -> Result<bool> {
        let dir = row
            .worktree
            .as_deref()
            .context("the ticket has no worktree")?;
        let commit = row
            .commit_sha
            .as_deref()
            .context("the ticket has no commit")?;
        self.must_be_clean(row)?;
        let config = Config::on_base(&self.root, row.spec.base.as_deref().unwrap_or("HEAD"))?;
        let logs = self.data.join("logs").join(self.key()).join(row.id());
        let mut passed = true;
        for name in &row.spec.gates {
            let g = config
                .gates
                .get(name)
                .with_context(|| format!("gate `{name}` is no longer configured on the base"))?;
            eprintln!("{}: gate {name}: {}", row.id(), g.run);
            let log = logs.join(format!("{}-{name}.log", short(commit)));
            let run = gate::run(name, g, dir, &log, &self.locks())?;
            passed &= run.exit_code == 0;
            self.store.gate_ran(row, commit, &run)?;
            // Leftovers would slip into the next commit. The tree was clean before
            // the gate, so all of this is the gate's own output.
            if !git::dirty(dir)?.is_empty() {
                git::run(dir, &["reset", "--quiet", "--hard", commit])?;
                git::run(dir, &["clean", "--quiet", "-fd"])?;
            }
        }
        Ok(passed)
    }

    fn must_be_clean(&self, row: &Row) -> Result<()> {
        let dir = row
            .worktree
            .as_deref()
            .context("the ticket has no worktree")?;
        let commit = row.commit_sha.as_deref().unwrap_or_default();
        if git::commit_of(dir, "HEAD")? != commit {
            bail!("{}'s branch moved after it was collected", row.id());
        }
        let left = git::dirty(dir)?;
        if !left.is_empty() {
            bail!(
                "{}'s worktree changed after it was collected:\n{}",
                row.id(),
                left.join("\n")
            );
        }
        Ok(())
    }

    fn delivery_report(&self, row: &Row, passed: bool) -> Result<String> {
        let (id, commit) = (row.id(), row.commit_sha.as_deref().unwrap_or_default());
        let mut s = format!("{id} delivered commit {}.\n", short(commit));
        s.push_str(&git::run(
            &self.root,
            &["diff", "--stat", "--stat-width=100", &row.base_sha, commit],
        )?);
        s.push('\n');
        for g in self.store.gates_on(row, commit)? {
            let _ = writeln!(s, "{}", gate::line(&g, true));
            if g.exit_code != 0 {
                let _ = writeln!(s, "{}", gate::tail(&g.log, 30));
            }
        }
        for f in self.baselines(row)? {
            let _ = writeln!(s, "WARNING: {f} records known violations and was changed.");
        }
        let _ = write!(
            s,
            "Read the diff: git diff {}..{}\nThen `accept {id}` or `reject {id}`.{}",
            short(&row.base_sha),
            short(commit),
            if passed {
                ""
            } else {
                " It cannot be accepted while a gate fails."
            }
        );
        Ok(s)
    }

    fn baselines(&self, row: &Row) -> Result<Vec<String>> {
        let commit = row.commit_sha.as_deref().unwrap_or_default();
        let args = [
            "diff",
            "--name-only",
            "--no-renames",
            "-z",
            &row.base_sha,
            commit,
        ];
        Ok(git::files(&self.root, &args)?
            .into_iter()
            .filter(|f| is_baseline(f))
            .collect())
    }

    // --------------------------------------------------------------- judgement

    pub fn accept(&self, id: &str, allow_baseline: bool) -> Result<String> {
        self.lead_only()?;
        let _ticket = self.ticket_lock(id)?;
        let mut row = self.store.get(&self.project(), id)?;
        if row.state != State::Delivered {
            bail!("{id} is {}, not delivered", row.state.as_str());
        }
        if row.spec.kind == Kind::Review {
            row.state = State::Accepted;
            self.store.save(&mut row)?;
            self.store.event(&row, "accepted", "")?;
            let findings = row.findings.unwrap_or_default();
            return Ok(format!(
                "{id} is closed. Its findings stay in {}.",
                findings.display()
            ));
        }
        self.gates_passed(&row)?;
        self.must_be_clean(&row)?;
        let baselines = self.baselines(&row)?;
        if !baselines.is_empty() && !allow_baseline {
            bail!(
                "{} records known violations and was changed. Read that diff, then confirm with \
                 `accept {id} --allow-baseline`",
                baselines.join(", ")
            );
        }
        row.state = State::Accepted;
        self.store.save(&mut row)?;
        let commit = row.commit_sha.as_deref().unwrap_or_default();
        self.store.event(&row, "accepted", commit)?;
        Ok(format!(
            "{id} is accepted at {}. Next: `merge {id}`.",
            short(commit)
        ))
    }

    fn gates_passed(&self, row: &Row) -> Result<()> {
        let commit = row
            .commit_sha
            .as_deref()
            .context("the ticket has no commit")?;
        let runs = self.store.gates_on(row, commit)?;
        for name in &row.spec.gates {
            match runs.iter().find(|r| r.gate == *name) {
                None => bail!("gate `{name}` has not run on {}", short(commit)),
                Some(r) if r.exit_code != 0 => {
                    bail!(
                        "gate `{name}` failed on {} with exit {}",
                        short(commit),
                        r.exit_code
                    )
                }
                Some(_) => {}
            }
        }
        Ok(())
    }

    /// Turn a delivery down; the same session gets the reason and goes on.
    pub fn reject(&self, id: &str, why: &str, choice: &Choice, force: bool) -> Result<String> {
        self.lead_only()?;
        must_say_something(why)?;
        let _ticket = self.ticket_lock(id)?;
        let row = self.store.get(&self.project(), id)?;
        if !matches!(row.state, State::Delivered | State::Accepted) {
            bail!(
                "{id} is {}, so there is no delivery to reject",
                row.state.as_str()
            );
        }
        if row.rejects >= MAX_REJECTS && !force {
            bail!(
                "{id} was already sent back {} times. Stop and tell the user what it is stuck on; \
                 go on with --force only if they agree",
                row.rejects
            );
        }
        let (mut next, moved) = self.choose(&row, choice)?;
        next.rejects += 1;
        self.store.event(&next, "rejected", why)?;
        Ok(moved + &self.another_round(&row, next, &Note::Rejected(why))?)
    }

    /// Answer a blocked worker.
    pub fn send(&self, id: &str, text: &str, choice: &Choice) -> Result<String> {
        self.lead_only()?;
        must_say_something(text)?;
        let _ticket = self.ticket_lock(id)?;
        let live = self.live(id)?;
        if live.is_working() || !matches!(live.row.state, State::Running | State::Blocked) {
            bail!(
                "{id} is {}; `send` is for a ticket that is blocked or could not be collected. \
                 Talk to a running session in its own window",
                live.label()
            );
        }
        let (next, moved) = self.choose(&live.row, choice)?;
        Ok(moved + &self.another_round(&live.row, next, &Note::Reply(text))?)
    }

    /// Put the lead's choice into the ticket's file and the copy the worker reads. Returns
    /// the ticket as it goes on, and what the lead has to know about that.
    fn choose(&self, row: &Row, choice: &Choice) -> Result<(Row, String)> {
        if choice.model.is_none() && choice.effort.is_none() {
            return Ok((row.clone(), String::new()));
        }
        let (file, old) = Ticket::find(&self.tickets_dir()?, row.id())?;
        let new = old.with(choice)?;
        let sent = Ticket::parse(&std::fs::read_to_string(&row.snapshot)?)?.with(choice)?;
        let (mut next, moved) = self.with_spec(row, sent.spec)?;
        std::fs::write(&file, &new.text)?;
        std::fs::write(&row.snapshot, &sent.text)?;
        // Any other change to the file still waits for `revise`.
        if row.spec_hash == hash(&old.text) {
            next.spec_hash = hash(&new.text);
        }
        Ok((next, moved))
    }

    /// The ticket with this spec. When that has another model, the work goes on in a copy
    /// of the Codex session: while the app has a session open, nobody else can change its
    /// settings. A Claude session is told by its next message. This can refuse, so it comes
    /// before anything is written.
    fn with_spec(&self, row: &Row, spec: Spec) -> Result<(Row, String)> {
        let same = spec.runs_with() == row.spec.runs_with();
        let mut next = row.clone();
        next.spec = spec;
        if same {
            return Ok((next, String::new()));
        }
        if next.spec.to == Client::Claude {
            let effort = next.spec.effort.as_deref();
            effort.map_or(Ok(()), claude::check_effort)?;
            return Ok((next, String::new()));
        }
        let (model, effort) = self.model_of(&next.spec);
        self.codex.check_model(model, effort)?;
        let Some(session) = &row.session else {
            return Ok((next, String::new()));
        };
        // Two sessions would work in the same worktree.
        if self.codex.is_busy(session)? {
            bail!(
                "{}'s session is still working; change its model when it is done or stopped",
                row.id()
            );
        }
        let project = self.codex.project_for(&self.root)?;
        let unnamed = self.open_codex(&mut next, &project, Some(session))?;
        let moved = format!(
            "{} goes on in a copy of its session, because the app does not let anyone change the \
             model of an open one. The old session is not used any more.{unnamed}\n",
            row.id()
        );
        Ok((next, moved))
    }

    /// The ticket file changed: freeze the new version and tell the same session.
    pub fn revise(&self, id: &str) -> Result<String> {
        self.lead_only()?;
        let _project = self.project_lock()?;
        let _ticket = self.ticket_lock(id)?;
        let (_, t) = Ticket::find(&self.tickets_dir()?, id)?;
        self.must_be_ready(&t)?;
        let live = self.live(id)?;
        let row = live.row;
        if row.is_over() {
            bail!("{id} is {}", row.state.as_str());
        }
        // Unlike Codex, a busy Claude session cannot be queued for; the new version
        // would open a second session in the same worktree.
        if row.spec.to == Client::Claude && live.phase == Some(Phase::Running) {
            bail!("{id}'s Claude session is still working; revise when it is done or stopped");
        }
        if row.spec_hash == hash(&t.text) {
            bail!("{id} has not changed since revision {}", row.revision);
        }
        let fixed = |s: &Spec| (s.to, s.kind, s.base.clone());
        if fixed(&row.spec) != fixed(&t.spec) {
            bail!("to, kind and base are fixed once a ticket is out; cancel it instead");
        }
        let (mut next, moved) = self.with_spec(&row, t.spec.clone())?;
        next.revision += 1;
        next.spec_hash = hash(&t.text);
        next.snapshot = self.snapshot(&next, &t)?;
        Ok(moved + &self.another_round(&row, next, &Note::Revised)?)
    }

    /// `old`: the ticket as its last round left it, maybe in another session.
    fn another_round(&self, old: &Row, mut row: Row, note: &Note) -> Result<String> {
        let last = self.read_round(old)?;
        self.take_back(old, &last)?;
        // The next round starts a new count, and the lead still has to see these.
        for words in last.interjections {
            self.store.event(&row, INTERJECTION, &words)?;
        }
        row.round += 1;
        self.send_round(&mut row, note, false)
    }

    /// Remove this round's message from the app's queue if it is still there.
    fn take_back(&self, row: &Row, round: &Round) -> Result<bool> {
        match (&row.session, row.spec.to) {
            (Some(s), Client::Codex) if round.phase(now_ms()) == Phase::Waiting => {
                self.codex.unqueue(s, &row.reference)
            }
            _ => Ok(false),
        }
    }

    pub fn cancel(&self, id: &str) -> Result<String> {
        self.lead_only()?;
        let _ticket = self.ticket_lock(id)?;
        let live = self.live(id)?;
        let mut row = live.row.clone();
        if row.is_over() {
            bail!("{id} is already {}", row.state.as_str());
        }
        let taken_back = match &live.round {
            Some(round) => self.take_back(&row, round)?,
            None => false,
        };
        row.state = State::Cancelled;
        self.store.save(&mut row)?;
        self.store.event(&row, "cancelled", "")?;
        let mut said = format!("{id} is cancelled. `clean {id}` removes its worktree.");
        if taken_back {
            said.push_str(" Its message had not started and was taken back.");
        } else if live.is_working() {
            // A queued message only arrives after the current turn, so only the user
            // can stop one that is under way.
            match (&row.spec.to, &row.session) {
                (Client::Codex, Some(s)) => {
                    self.codex.show(s)?;
                    said.push_str(" Its session is still working: the window is open, press stop.");
                }
                _ => said.push_str(" If its chat is still open, stop it there or leave it unsent."),
            }
        }
        Ok(said)
    }

    // ------------------------------------------------------------------ merge

    /// Put an accepted ticket on its base as one commit. When the base has moved,
    /// the commit changes, so its gates run again before anything is merged.
    pub fn merge(&self, id: &str) -> Result<String> {
        self.lead_only()?;
        // The next merge has to see this one.
        let _merge = self.lock("merge")?;
        let _ticket = self.ticket_lock(id)?;
        let mut row = self.store.get(&self.project(), id)?;
        if row.spec.kind == Kind::Review {
            bail!("{id} is a review; there is nothing to merge");
        }
        if row.state != State::Accepted {
            bail!("{id} is {}, not accepted", row.state.as_str());
        }
        self.gates_passed(&row)?;
        self.must_be_clean(&row)?;
        let base = row.spec.base.clone().context("the ticket has no base")?;
        let tip = git::commit_of(&self.root, &format!("refs/heads/{base}"))?;
        let commit = row.commit_sha.clone().unwrap_or_default();
        let count = git::run(
            &self.root,
            &["rev-list", "--count", &format!("{tip}..{commit}")],
        )?;
        let direct = tip == row.base_sha && count == "1";
        let mut said = String::new();
        if !direct {
            self.move_onto(&mut row, &tip, &commit)?;
            let _ = writeln!(
                said,
                "{id} was moved onto {} and its gates passed again.",
                short(&tip)
            );
        }
        let commit = row.commit_sha.clone().unwrap_or_default();
        match git::checked_out_at(&self.root, &base)? {
            Some(dir) => git::run(&dir, &["merge", "--quiet", "--ff-only", &commit])?,
            None => git::run(
                &self.root,
                &["update-ref", &format!("refs/heads/{base}"), &commit, &tip],
            )?,
        };
        row.state = State::Merged;
        self.store.save(&mut row)?;
        self.store.event(&row, "merged", &commit)?;
        let _ = write!(
            said,
            "{id} is on `{base}` as {}. Nothing was pushed.",
            short(&commit)
        );
        match self.discard_worktree(&row, false) {
            Ok(()) => {
                row.worktree = None;
                row.branch = None;
                self.store.save(&mut row)?;
            }
            Err(e) => {
                let _ = write!(said, "\nIts worktree is still there: {e:#}");
            }
        }
        Ok(said)
    }

    /// Redo the ticket's work as one commit on top of `tip` and test that commit.
    fn move_onto(&self, row: &mut Row, tip: &str, old: &str) -> Result<()> {
        let id = row.id().to_string();
        let dir = row.worktree.clone().context("the ticket has no worktree")?;
        // Keep the accepted commit reachable, whatever happens next.
        let keep = format!("refs/arcgentic/{id}/round-{}", row.round);
        git::run(&dir, &["update-ref", &keep, old])?;
        git::run(&dir, &["reset", "--quiet", "--hard", tip])?;
        let applied = git::output(&dir, &["merge", "--quiet", "--squash", old])?;
        row.base_sha = tip.to_string();
        if !applied.status.success() {
            let files = git::files(&dir, &["diff", "--name-only", "--diff-filter=U", "-z"])?;
            if files.is_empty() {
                git::run(&dir, &["reset", "--quiet", "--hard", old])?;
                bail!("{}", String::from_utf8_lossy(&applied.stderr).trim());
            }
            // The markers stay in the files for the worker; the index must not stay
            // in conflict or the next collect could not commit.
            git::run(&dir, &["add", "--all"])?;
            row.commit_sha = None;
            let why = format!(
                "conflicts with the new base in {}; the markers are in its worktree",
                files.join(", ")
            );
            self.block(row, &why)?;
            bail!(
                "{id} {why}. `send {id}` asks its session to resolve them; regenerate generated files."
            );
        }
        if git::ok(&dir, &["diff", "--cached", "--quiet"]) {
            git::run(&dir, &["reset", "--quiet", "--hard", old])?;
            bail!("everything in {id} is already on the base; cancel it");
        }
        let message = git::run(&dir, &["log", "-1", "--format=%B", old])?;
        git::run(&dir, &["commit", "--quiet", "-m", &message])?;
        row.commit_sha = Some(git::commit_of(&dir, "HEAD")?);
        self.store.save(row)?;
        if !self.run_gates(row)? {
            let report = self.delivery_report(row, false)?;
            self.block(row, "a gate fails on top of the new base")?;
            bail!("{id} no longer passes on top of {}:\n{report}", short(tip));
        }
        Ok(())
    }

    // ------------------------------------------------- an open Claude session

    fn claude_session(&self) -> Result<&str> {
        self.caller
            .session
            .as_deref()
            .filter(|_| self.caller.client == Some(Client::Claude))
            .context("this only works inside a Claude Code session")
    }

    /// What the session that got a ticket still has to change about itself. The day
    /// and number in its name depend on when the user sent the message, and the link
    /// that opened it cannot carry a model.
    pub fn begin(&self, id: &str) -> Result<String> {
        let session = self.claude_session()?;
        let _ticket = self.ticket_lock(id)?;
        let mut row = self.live(id)?.row;
        let is_me = |s: &Option<String>| s.as_deref() == Some(session);
        if row.spec.to != Client::Claude || row.is_over() {
            bail!("{id} is not out with a Claude session");
        }
        if is_me(&row.lead_session) || (row.session.is_some() && !is_me(&row.session)) {
            bail!("{id} is for another session");
        }
        let mut all = self.claude.app_sessions();
        let me = all.iter().position(|s| is_me(&s.cli_session_id));
        let me = me.map(|at| all.swap_remove(at));

        let mut said = String::new();
        let mut steps = Vec::new();
        // A session that was open before keeps the name it has.
        if let Some(me) = me.as_ref().filter(|me| me.created_at >= row.round_at) {
            all.retain(|s| s.origin_cwd == me.origin_cwd && s.scheduled_task_id.is_none());
            let others: Vec<Listed> = all
                .into_iter()
                .map(|s| Listed {
                    created_ms: s.created_at,
                    name: s.title,
                })
                .collect();
            if let Some(name) = self.name_of(&row, me.created_at, &others)? {
                if name != me.title {
                    steps.push(("set_session_title", "title", name.clone()));
                }
                row.session_name = Some(name);
                self.store.save(&mut row)?;
            }
        } else if me.is_none() {
            said.push_str("The Claude app does not list this session, so leave its name.\n");
        }
        let (model, effort) = me.map_or((None, None), |me| (me.model, me.effort));
        let switches = row.spec.model.is_some() && row.spec.model != model;
        if let Some(model) = row.spec.model.filter(|_| switches) {
            steps.push(("set_session_model", "model", model));
        }
        // Another model may come with another effort.
        if let Some(want) = row
            .spec
            .effort
            .filter(|e| switches || effort.as_ref() != Some(e))
        {
            steps.push(("set_session_effort", "effort", want));
        }
        if steps.is_empty() {
            return Ok(said + "Nothing to set. Go on with the ticket.");
        }
        said.push_str(
            "Before the ticket, call these tools of the Claude app in this order, each with \
             session_id \"self\". If they are deferred, load them first.\n",
        );
        for (tool, field, value) in steps {
            let value = serde_json::Value::from(value);
            let _ = writeln!(said, "- mcp__ccd_session_mgmt__{tool} with {field} {value}");
        }
        said.push_str(
            "If the name cannot be set, go on and say so in your last message. If the model or \
             effort cannot be set, stop as blocked and give the app's answer as the reason.",
        );
        Ok(said)
    }

    /// Block until this Claude session is handed work, then return its text.
    pub fn next(&self, ticket: Option<&str>) -> Result<String> {
        let session = self.claude_session()?;
        let waiter = self.store.wait_for_work(&self.project(), ticket, session)?;
        let got = self.wait_for_message(waiter, ticket);
        self.store.stop_waiting(waiter)?;
        got
    }

    fn wait_for_message(&self, waiter: i64, ticket: Option<&str>) -> Result<String> {
        loop {
            if let Some(text) = self.store.take_work(waiter)? {
                return Ok(text);
            }
            if let Some(id) = ticket {
                let row = self.store.get(&self.project(), id)?;
                if row.is_over() {
                    return Ok(format!(
                        "{id} is {}; nothing more to do.",
                        row.state.as_str()
                    ));
                }
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    }

    // ------------------------------------------------------------------ clean

    /// Remove a finished ticket's worktree and branch, never losing uncommitted work
    /// unless told to.
    pub fn clean(&self, id: &str, force: bool) -> Result<String> {
        self.lead_only()?;
        let _ticket = self.ticket_lock(id)?;
        let mut row = self.store.get(&self.project(), id)?;
        if !row.is_over() {
            bail!("{id} is {}; cancel or merge it first", row.state.as_str());
        }
        if row.worktree.is_none() {
            return Ok(format!("{id} has nothing left to remove."));
        }
        self.discard_worktree(&row, force)?;
        row.worktree = None;
        row.branch = None;
        self.store.save(&mut row)?;
        Ok(format!("{id}: worktree and branch removed."))
    }

    fn discard_worktree(&self, row: &Row, force: bool) -> Result<()> {
        // Every refusal comes before the first removal.
        let unmerged = row.state != State::Merged && row.commit_sha.is_some();
        if let Some(branch) = row.branch.as_deref().filter(|_| unmerged && !force) {
            bail!("{branch} holds work that was never merged; use --force to delete it");
        }
        if let Some(dir) = row.worktree.as_deref().filter(|d| d.exists()) {
            let left = git::dirty(dir)?;
            if !left.is_empty() && !force {
                bail!(
                    "{} has uncommitted changes; look at them, then use --force:\n{}",
                    dir.display(),
                    left.join("\n")
                );
            }
            // --force also covers ignored files such as build output.
            let dir = dir.to_string_lossy();
            git::run(&self.root, &["worktree", "remove", "--force", &dir])?;
        }
        git::run(&self.root, &["worktree", "prune"])?;
        if let Some(branch) = &row.branch
            && git::commit_of(&self.root, &format!("refs/heads/{branch}")).is_ok()
        {
            git::run(&self.root, &["branch", "--quiet", "-D", branch])?;
        }
        Ok(())
    }
}

/// How long the app gets to start a round. `ARCGENTIC_START_LIMIT` is in seconds.
fn start_limit() -> Duration {
    match seconds_from_env("ARCGENTIC_START_LIMIT") {
        Some(limit) => limit,
        None if app_is_running("ChatGPT") => START_LIMIT,
        None => COLD_START_LIMIT,
    }
}

fn seconds_from_env(name: &str) -> Option<Duration> {
    let set = std::env::var(name).ok()?;
    set.parse().ok().map(Duration::from_secs)
}

pub fn app_is_running(name: &str) -> bool {
    Command::new("pgrep")
        .args(["-xq", name])
        .status()
        .is_ok_and(|s| s.success())
}

/// How to call this program again, for texts that other sessions will run.
pub fn exe() -> String {
    let path = std::env::current_exe().unwrap_or_else(|_| "arcgentic".into());
    let path = path.to_string_lossy();
    if path.contains(' ') {
        format!("'{path}'")
    } else {
        path.into_owned()
    }
}

impl Flow {
    /// One read-only turn with nothing to do, to prove the route end to end.
    pub fn trial(&self, model: &str, effort: &str) -> Result<String> {
        const ID: &str = "DOCTOR-1";
        self.codex.check_model(model, effort)?;
        let project = self.codex.project_for(&self.root)?;
        let settings = Session {
            project: &project,
            title: "arcgentic doctor (safe to delete)",
            model,
            effort,
            writable: None,
        };
        let session = self.codex.open_session(&settings, None)?;
        let reference = uuid::Uuid::new_v4().simple().to_string();
        let text = format!(
            "Connection check from arcgentic (ref {reference}). Read and change nothing, run no \
             command, do not rename this session. Reply with exactly this line:\n\
             RESULT ticket={ID} status=done"
        );
        // Before `send`, which opens the app: afterwards a cold start looks like a warm one.
        let limit = start_limit();
        self.codex.send(&session, &reference, &text)?;
        let round = self
            .codex
            .wait_started(&session, &reference, ID, limit)?
            .context("the app did not start the session in time")?;
        self.codex.make_visible(&session)?;
        let wrong = round
            .context
            .as_ref()
            .map(|c| codex::wrong_settings(c, &settings))
            .unwrap_or_default();
        if !wrong.is_empty() {
            bail!("the app ran it with other settings: {}", wrong.join("; "));
        }
        let deadline = Instant::now() + Duration::from_secs(180);
        loop {
            match self.codex.round(&session, &reference, ID)?.phase(now_ms()) {
                Phase::Done => return Ok(format!("Session {session} started and answered.")),
                Phase::Blocked(why) => bail!("{why}"),
                _ if Instant::now() > deadline => bail!("no answer within 180s"),
                _ => std::thread::sleep(Duration::from_millis(500)),
            }
        }
    }
}
