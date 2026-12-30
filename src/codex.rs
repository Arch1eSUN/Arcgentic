//! Everything that touches the ChatGPT desktop app, which runs Codex sessions.
//!
//! The app must own the session: one that an outside process runs shows up empty
//! in the app. So each step uses its own short-lived `codex app-server`: one
//! creates the session, a second reads the settings back, a third queues the
//! message, and a link then tells the app to run it. If the creating process
//! queued the message itself, the turn would start there and die with it.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};

use crate::names::Listed;
use crate::round::{Phase, Round};
use crate::store::now_ms;

pub const APP: &str = "/Applications/ChatGPT.app";
const CALL_LIMIT: Duration = Duration::from_secs(30);
const ARCHIVED: &str = "archived_sessions";

/// Methods and the parameters we rely on; `doctor` checks them against the
/// interface the installed app describes.
pub const NEEDED: [(&str, &str, &[&str]); 13] = [
    ("project/list", "ProjectListParams", &["cursor", "limit"]),
    (
        "project/create",
        "ProjectCreateParams",
        &["idempotencyKey", "name", "roots"],
    ),
    ("model/list", "ModelListParams", &["cursor"]),
    (
        "thread/list",
        "ThreadListParams",
        &["cursor", "limit", "projectId", "archived"],
    ),
    (
        "thread/start",
        "ThreadStartParams",
        &[
            "cwd",
            "projectId",
            "runtimeWorkspaceRoots",
            "permissions",
            "model",
            "approvalPolicy",
            "approvalsReviewer",
            "config",
        ],
    ),
    (
        "thread/fork",
        "ThreadForkParams",
        &[
            "threadId",
            "excludeTurns",
            "cwd",
            "runtimeWorkspaceRoots",
            "permissions",
            "model",
            "approvalPolicy",
            "approvalsReviewer",
            "config",
        ],
    ),
    (
        "thread/name/set",
        "ThreadSetNameParams",
        &["threadId", "name"],
    ),
    (
        "thread/settings/update",
        "ThreadSettingsUpdateParams",
        &[
            "threadId",
            "effort",
            "model",
            "permissions",
            "approvalPolicy",
            "approvalsReviewer",
        ],
    ),
    (
        "thread/resume",
        "ThreadResumeParams",
        &["threadId", "excludeTurns"],
    ),
    (
        "thread/queue/add",
        "ThreadQueueAddParams",
        &["threadId", "clientUserMessageId", "input"],
    ),
    ("thread/unarchive", "ThreadUnarchiveParams", &["threadId"]),
    ("thread/queue/list", "ThreadQueueListParams", &["threadId"]),
    (
        "thread/queue/delete",
        "ThreadQueueDeleteParams",
        &["threadId", "queuedSubmissionId"],
    ),
];

pub struct Codex {
    pub bin: PathBuf,
    /// `~/.codex`, where the app keeps its session records.
    pub home: PathBuf,
    /// Opens links; `open` outside tests.
    pub opener: PathBuf,
    /// Asks macOS about windows; `osascript` outside tests.
    pub osascript: PathBuf,
}

/// Needs no permission. The app also owns a few strips as high as the menu bar.
const HAS_WINDOW: &str = r#"ObjC.import("CoreGraphics");
ObjC.deepUnwrap(ObjC.castRefToObject($.CGWindowListCopyWindowInfo(0, 0))).some(w =>
  w.kCGWindowOwnerName === "ChatGPT" && w.kCGWindowLayer === 0 && w.kCGWindowBounds.Height > 50)"#;

const NOTIFICATION: &str = "display notification (item 2 of argv) with title (item 1 of argv)";

#[derive(Debug, Clone, PartialEq)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub root: PathBuf,
}

/// What a session must be set to before anything is sent to it.
#[derive(Debug, Clone)]
pub struct Session<'a> {
    pub project: &'a Project,
    pub title: &'a str,
    pub model: &'a str,
    pub effort: &'a str,
    /// The only folder it may write to; `None` makes it read-only.
    pub writable: Option<&'a Path>,
}

struct Server {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<Value>,
    next_id: i64,
}

impl Server {
    fn start(bin: &Path) -> Result<Self> {
        let mut child = Command::new(bin)
            .args(["app-server", "--listen", "stdio://"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .with_context(|| format!("start {}", bin.display()))?;
        let stdout = child.stdout.take().context("no stdout")?;
        let (tx, lines) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if let Ok(v) = serde_json::from_str(&line)
                    && tx.send(v).is_err()
                {
                    break;
                }
            }
        });
        let stdin = child.stdin.take();
        let mut s = Self {
            child,
            stdin,
            lines,
            next_id: 0,
        };
        s.call(
            "initialize",
            json!({
                "clientInfo": {"name": "arcgentic", "title": "Arcgentic",
                               "version": env!("CARGO_PKG_VERSION")},
                "capabilities": {"experimentalApi": true},
            }),
        )?;
        s.send(json!({"method": "initialized"}))?;
        Ok(s)
    }

    fn send(&mut self, message: Value) -> Result<()> {
        let stdin = self.stdin.as_mut().context("the app-server is closed")?;
        writeln!(stdin, "{message}")?;
        Ok(stdin.flush()?)
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        self.next_id += 1;
        let id = self.next_id;
        self.send(json!({"id": id, "method": method, "params": params}))?;
        let deadline = Instant::now() + CALL_LIMIT;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let mut m = match self.lines.recv_timeout(left) {
                Ok(m) => m,
                Err(RecvTimeoutError::Timeout) => {
                    bail!("{method}: no answer in {}s", CALL_LIMIT.as_secs())
                }
                Err(RecvTimeoutError::Disconnected) => bail!("{method}: the app-server exited"),
            };
            if m.get("method").is_some() {
                // It may ask us things; nobody here can approve anything.
                if let Some(asked) = m.get("id") {
                    let no = json!({"id": asked,
                        "error": {"code": -32601, "message": "not supported by arcgentic"}});
                    self.send(no)?;
                }
            } else if m["id"] == id {
                if let Some(e) = m.get("error") {
                    let said = e["message"]
                        .as_str()
                        .map_or_else(|| e.to_string(), Into::into);
                    bail!("{method}: {said}");
                }
                return Ok(m["result"].take());
            }
        }
    }

    /// Every page of a `*/list` method.
    fn list(&mut self, method: &str, mut params: Value) -> Result<Vec<Value>> {
        let mut all = Vec::new();
        params["limit"] = 100.into();
        loop {
            let mut page = self.call(method, params.clone())?;
            if let Value::Array(rows) = page["data"].take() {
                all.extend(rows);
            }
            params["cursor"] = page["nextCursor"].take();
            if params["cursor"].is_null() {
                return Ok(all);
            }
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        // Closing stdin lets it write everything out and leave by itself.
        self.stdin = None;
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

const REVIEWER: &str = "auto_review";
const APPROVAL: &str = "on-request";

impl Session<'_> {
    fn permissions(&self) -> &'static str {
        match self.writable {
            Some(_) => ":workspace",
            None => ":read-only",
        }
    }

    /// Every way the session differs from what was asked for.
    fn mismatches(&self, seen: &Value) -> Vec<String> {
        let root = json!(self.project.root);
        let mut want = vec![
            ("model", &seen["model"], json!(self.model)),
            ("effort", &seen["reasoningEffort"], json!(self.effort)),
            ("approval policy", &seen["approvalPolicy"], json!(APPROVAL)),
            (
                "approvals reviewer",
                &seen["approvalsReviewer"],
                json!(REVIEWER),
            ),
            ("folder", &seen["cwd"], root),
        ];
        let sandbox = &seen["sandbox"];
        match self.writable {
            Some(dir) => {
                want.push(("sandbox", &sandbox["type"], json!("workspaceWrite")));
                want.push(("writable folders", &sandbox["writableRoots"], json!([dir])));
            }
            None => want.push(("sandbox", &sandbox["type"], json!("readOnly"))),
        }
        want.into_iter()
            .filter(|(_, got, want)| *got != want)
            .map(|(what, got, want)| format!("{what} is {got}, not {want}"))
            .collect()
    }
}

impl Codex {
    pub fn projects(&self) -> Result<Vec<Project>> {
        let rows = Server::start(&self.bin)?.list("project/list", json!({}))?;
        Ok(rows
            .iter()
            .flat_map(|p| {
                let roots = p["roots"].as_array().cloned().unwrap_or_default();
                let (id, name) = (text(&p["id"]), text(&p["name"]));
                roots.into_iter().map(move |r| Project {
                    id: id.clone(),
                    name: name.clone(),
                    root: PathBuf::from(text(&r["path"])),
                })
            })
            .collect())
    }

    /// The project whose folder is, or contains, this repository. Codex files a
    /// session under a project only when it opens in exactly that folder.
    pub fn project_for(&self, repo: &Path) -> Result<Project> {
        best_project(self.projects()?, repo).ok_or_else(|| {
            anyhow!(
                "Codex has no project for {}, so the session would end up outside your projects. \
                 Open this folder once in the app, or run `arcgentic project add`",
                repo.display()
            )
        })
    }

    pub fn create_project(&self, name: &str, root: &Path) -> Result<Project> {
        let mut server = Server::start(&self.bin)?;
        let made = server.call(
            "project/create",
            json!({"idempotencyKey": uuid::Uuid::new_v4().to_string(), "name": name,
                   "roots": [{"path": root}]}),
        )?;
        Ok(Project {
            id: text(&made["project"]["id"]),
            name: name.into(),
            root: root.into(),
        })
    }

    /// Every model the account has, with the efforts it takes.
    pub fn models(&self) -> Result<Vec<(String, Vec<String>)>> {
        let rows = Server::start(&self.bin)?.list("model/list", json!({}))?;
        let efforts = |m: &Value| {
            let all = m["supportedReasoningEfforts"].as_array().into_iter();
            all.flatten().map(|e| text(&e["reasoningEffort"])).collect()
        };
        Ok(rows
            .iter()
            .map(|m| (text(&m["model"]), efforts(m)))
            .collect())
    }

    /// Refuse a model or effort the account does not have before anything is created.
    pub fn check_model(&self, model: &str, effort: &str) -> Result<()> {
        let models = self.models()?;
        let Some((_, efforts)) = models.iter().find(|(name, _)| name == model) else {
            let known: Vec<&str> = models.iter().map(|(name, _)| name.as_str()).collect();
            bail!(
                "Codex has no model `{model}`; it offers {}",
                known.join(", ")
            );
        };
        if !efforts.is_empty() && !efforts.iter().any(|e| e == effort) {
            bail!(
                "{model} has no effort `{effort}`; it offers {}",
                efforts.join(", ")
            );
        }
        Ok(())
    }

    /// The project's sessions, archived ones included.
    pub fn sessions_in(&self, project: &Project) -> Result<Vec<Listed>> {
        let mut server = Server::start(&self.bin)?;
        let mut all = Vec::new();
        for archived in [false, true] {
            let of = json!({"projectId": project.id, "archived": archived});
            all.extend(server.list("thread/list", of)?);
        }
        Ok(all
            .iter()
            .map(|t| Listed {
                created_ms: t["createdAt"].as_i64().unwrap_or_default() * 1000,
                name: text(&t["name"]),
            })
            .collect())
    }

    /// Create the session and prove, from a second process, that its settings held.
    /// `from`: a session to copy, with everything that was said there.
    pub fn open_session(&self, s: &Session, from: Option<&str>) -> Result<String> {
        let id = self.create_session(s, from)?;
        self.check_session(&id, s)
            .map_err(|e| match self.delete_session(&id) {
                Ok(()) => e,
                Err(left) => e.context(format!("could not remove the unused session: {left:#}")),
            })?;
        Ok(id)
    }

    fn create_session(&self, s: &Session, from: Option<&str>) -> Result<String> {
        if let Some(from) = from {
            self.bring_back(from)?;
        }
        let mut server = Server::start(&self.bin)?;
        let mut start = json!({
            "cwd": s.project.root,
            "permissions": s.permissions(),
            "model": s.model,
            "approvalPolicy": APPROVAL,
            "approvalsReviewer": REVIEWER,
            "config": {"model_reasoning_effort": s.effort},
        });
        if let Some(dir) = s.writable {
            start["runtimeWorkspaceRoots"] = json!([dir]);
        }
        let method = if let Some(from) = from {
            start["threadId"] = from.into();
            start["excludeTurns"] = true.into();
            "thread/fork"
        } else {
            start["projectId"] = s.project.id.as_str().into();
            "thread/start"
        };
        let started = server.call(method, start)?;
        let id = text(&started["thread"]["id"]);
        server.call("thread/name/set", json!({"threadId": id, "name": s.title}))?;
        // The app drops what thread/start was given when it loads the session, and
        // falls back to the user's defaults, which may be full access. Only
        // settings written this way survive.
        server.call(
            "thread/settings/update",
            json!({
                "threadId": id,
                "model": s.model,
                "effort": s.effort,
                "permissions": s.permissions(),
                "approvalPolicy": APPROVAL,
                "approvalsReviewer": REVIEWER,
            }),
        )?;
        Ok(id)
    }

    fn check_session(&self, id: &str, s: &Session) -> Result<()> {
        let mut server = Server::start(&self.bin)?;
        let seen = server.call(
            "thread/resume",
            json!({"threadId": id, "excludeTurns": true}),
        )?;
        let wrong = s.mismatches(&seen);
        if !wrong.is_empty() {
            bail!(
                "the session did not keep its settings: {}",
                wrong.join("; ")
            );
        }
        Ok(())
    }

    pub fn delete_session(&self, id: &str) -> Result<()> {
        Server::start(&self.bin)?.call("thread/delete", json!({"threadId": id}))?;
        Ok(())
    }

    /// Put a message in the session's queue and have the app run it.
    pub fn send(&self, session: &str, reference: &str, message: &str) -> Result<()> {
        self.bring_back(session)?;
        Server::start(&self.bin)?.call(
            "thread/queue/add",
            json!({"threadId": session, "clientUserMessageId": reference,
                   "input": [{"type": "text", "text": message}]}),
        )?;
        self.wake(session)
    }

    /// Users archive a session that looks finished; the app then refuses to copy it and
    /// everything about its queue.
    fn bring_back(&self, session: &str) -> Result<()> {
        let archived = self.home.join(ARCHIVED);
        if self
            .record_of(session)
            .is_some_and(|f| f.starts_with(archived))
        {
            Server::start(&self.bin)?.call("thread/unarchive", json!({"threadId": session}))?;
        }
        Ok(())
    }

    /// Take back a message the app has not started. `false`: it is no longer queued.
    pub fn unqueue(&self, session: &str, reference: &str) -> Result<bool> {
        self.bring_back(session)?;
        let mut server = Server::start(&self.bin)?;
        let queued = server.call("thread/queue/list", json!({"threadId": session}))?;
        let ours = queued["data"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|m| m["clientUserMessageId"] == reference);
        let Some(ours) = ours else { return Ok(false) };
        server.call(
            "thread/queue/delete",
            json!({"threadId": session, "queuedSubmissionId": ours["id"]}),
        )?;
        Ok(true)
    }

    /// After the user stops a session, the app holds its queue until they press Resume.
    pub fn was_stopped(&self, session: &str) -> Result<bool> {
        self.last_turn_is(session, "turn_aborted")
    }

    pub fn is_busy(&self, session: &str) -> Result<bool> {
        self.last_turn_is(session, "task_started")
    }

    fn last_turn_is(&self, session: &str, wanted: &str) -> Result<bool> {
        let Some(file) = self.record_of(session) else {
            return Ok(false);
        };
        Ok(records(&file)?
            .iter()
            .rev()
            .filter_map(|r| r["payload"]["type"].as_str())
            .find(|kind| matches!(*kind, "task_started" | "task_complete" | "turn_aborted"))
            == Some(wanted))
    }

    /// When the session last wrote to its record, in milliseconds since 1970.
    pub fn last_sign_ms(&self, session: &str) -> i64 {
        self.record_of(session).map_or(0, |f| modified_ms(&f))
    }

    /// A notification from macOS.
    pub fn tell_user(&self, title: &str, text: &str) -> Result<()> {
        let out = Command::new(&self.osascript)
            .args(["-e", "on run argv", "-e", NOTIFICATION, "-e", "end run"])
            .args([title, text])
            .output()
            .context("show a notification")?;
        if !out.status.success() {
            bail!(
                "could not show a notification: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            );
        }
        Ok(())
    }

    pub fn wake(&self, session: &str) -> Result<()> {
        self.open_link(&format!("codex://threads/wake/{session}"), true)
    }

    /// The app can work without any window: after a link started it, or when the user
    /// closed it. Open one behind the others then; leave an open one as it is.
    pub fn make_visible(&self, session: &str) -> Result<()> {
        let has_window = Command::new(&self.osascript)
            .args(["-l", "JavaScript", "-e", HAS_WINDOW])
            .output()
            .is_ok_and(|o| o.stdout.starts_with(b"true"));
        if has_window {
            return Ok(());
        }
        self.open_link(&format!("codex://threads/{session}"), true)
    }

    /// Bring the session's window to the front.
    pub fn show(&self, session: &str) -> Result<()> {
        self.open_link(&format!("codex://threads/{session}"), false)
    }

    /// A new chat with the message filled in; the user presses send.
    pub fn prefill(&self, folder: &Path, message: &str) -> Result<()> {
        let folder = folder.to_string_lossy();
        let link = format!(
            "codex://new?path={}&prompt={}",
            url_encode(&folder),
            url_encode(message)
        );
        self.open_link(&link, false)
    }

    fn open_link(&self, link: &str, behind: bool) -> Result<()> {
        open_link(&self.opener, link, behind)
    }

    /// Wait until the app has really started this round; "queued" is not proof.
    /// `None`: it did not within `limit`.
    pub fn wait_started(
        &self,
        session: &str,
        reference: &str,
        ticket: &str,
        limit: Duration,
    ) -> Result<Option<Round>> {
        let deadline = Instant::now() + limit;
        let mut halfway = Some(Instant::now() + limit / 2);
        loop {
            let round = self.round(session, reference, ticket)?;
            if round.phase(now_ms()) != Phase::Waiting {
                return Ok(Some(round));
            }
            let now = Instant::now();
            if now >= deadline {
                return Ok(None);
            }
            if halfway.is_some_and(|h| now >= h) {
                halfway = None;
                self.wake(session)?;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }

    pub fn round(&self, session: &str, reference: &str, ticket: &str) -> Result<Round> {
        let mut round = Round::new(reference, ticket);
        if let Some(file) = self.record_of(session) {
            for record in records(&file)? {
                round.feed_codex(&record);
            }
        }
        Ok(round)
    }

    /// The session's record; it moves when the session is archived.
    pub fn record_of(&self, session: &str) -> Option<PathBuf> {
        let suffix = format!("{session}.jsonl");
        ["sessions", ARCHIVED]
            .iter()
            .find_map(|d| find_file(&self.home.join(d), &|name| name.ends_with(&suffix)))
    }

    /// The session a user started by hand from a prefilled chat.
    pub fn session_with(&self, reference: &str, since_ms: i64) -> Option<String> {
        let mut found = None;
        walk(&self.home.join("sessions"), &mut |path| {
            if found.is_none() && created_ms(path) >= since_ms {
                let mentions =
                    std::fs::read(path).is_ok_and(|b| find_bytes(&b, reference.as_bytes()));
                if mentions {
                    let mut r = Round::new(reference, "");
                    for record in records(path).unwrap_or_default() {
                        r.feed_codex(&record);
                    }
                    if r.phase(0) != Phase::Waiting {
                        found = session_id_of(path);
                    }
                }
            }
        });
        found
    }
}

/// Compare what the app says it used for the running round with what was asked.
pub fn wrong_settings(context: &Value, s: &Session) -> Vec<String> {
    let sandbox = &context["sandbox_policy"];
    let kind = match s.writable {
        Some(_) => "workspace-write",
        None => "read-only",
    };
    let mut want = vec![
        ("model", &context["model"], json!(s.model)),
        ("effort", &context["effort"], json!(s.effort)),
        (
            "approval policy",
            &context["approval_policy"],
            json!(APPROVAL),
        ),
        ("folder", &context["cwd"], json!(s.project.root)),
        ("sandbox", &sandbox["type"], json!(kind)),
    ];
    // The app always adds the system's temporary folders; anything else is too much.
    let mut roots = sandbox["writable_roots"].clone();
    if let Some(list) = roots.as_array_mut() {
        list.retain(|r| !is_temp_folder(r.as_str().unwrap_or_default()));
    }
    if let Some(dir) = s.writable {
        want.push(("writable folders", &roots, json!([dir])));
    }
    want.into_iter()
        .filter(|(_, got, want)| *got != want)
        .map(|(what, got, want)| format!("{what} is {got}, not {want}"))
        .collect()
}

/// `/tmp`, or this user's own folder as `$TMPDIR` names it.
fn is_temp_folder(path: &str) -> bool {
    let path = path.strip_prefix("/private").unwrap_or(path);
    path == "/tmp" || (path.starts_with("/var/folders/") && path.ends_with("/T"))
}

fn best_project(all: Vec<Project>, repo: &Path) -> Option<Project> {
    all.into_iter()
        .filter(|p| {
            let root = p.root.canonicalize().unwrap_or_else(|_| p.root.clone());
            repo.starts_with(root)
        })
        .max_by_key(|p| p.root.components().count())
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_string()
}

pub fn open_link(opener: &Path, link: &str, behind: bool) -> Result<()> {
    let mut c = Command::new(opener);
    if behind {
        c.arg("-g");
    }
    let out = c.arg(link).output().context("open the link")?;
    if !out.status.success() {
        bail!(
            "could not open {}: {}",
            link.split('?').next().unwrap_or(link),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(())
}

pub fn url_encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// The records of a session file. The app may be halfway through writing the last
/// line, so a line that does not parse is skipped.
pub fn records(file: &Path) -> Result<Vec<Value>> {
    let f = std::fs::File::open(file).with_context(|| format!("open {}", file.display()))?;
    Ok(BufReader::new(f)
        .split(b'\n')
        .map_while(Result::ok)
        .filter_map(|l| serde_json::from_slice(&l).ok())
        .collect())
}

pub fn walk(dir: &Path, each: &mut dyn FnMut(&Path)) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            walk(&path, each);
        } else if path.extension().is_some_and(|e| e == "jsonl") {
            each(&path);
        }
    }
}

fn find_file(dir: &Path, wanted: &dyn Fn(&str) -> bool) -> Option<PathBuf> {
    let mut found = None;
    walk(dir, &mut |p| {
        if found.is_none() && p.file_name().is_some_and(|n| wanted(&n.to_string_lossy())) {
            found = Some(p.to_path_buf());
        }
    });
    found
}

/// A session someone started from a prefilled chat has a new record. Those that merely
/// went on since can add up to gigabytes.
pub fn created_ms(path: &Path) -> i64 {
    ms(path.metadata().and_then(|m| m.created()))
}

pub fn modified_ms(path: &Path) -> i64 {
    ms(path.metadata().and_then(|m| m.modified()))
}

/// In milliseconds since 1970; 0 if unknown.
fn ms(time: std::io::Result<std::time::SystemTime>) -> i64 {
    time.ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis() as i64)
}

pub fn find_bytes(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

/// `rollout-2026-12-24T04-38-54-<uuid>.jsonl`
fn session_id_of(path: &Path) -> Option<String> {
    let stem = path.file_stem()?.to_str()?;
    stem.get(stem.len().checked_sub(36)?..).map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(name: &str, root: &str) -> Project {
        Project {
            id: name.into(),
            name: name.into(),
            root: root.into(),
        }
    }

    #[test]
    fn the_closest_enclosing_project_wins() {
        let all = vec![
            project("all", "/work"),
            project("app", "/work/app"),
            project("app2", "/work/app2"),
        ];
        let pick = |repo: &str| best_project(all.clone(), Path::new(repo)).map(|p| p.name);
        assert_eq!(pick("/work/app").as_deref(), Some("app"));
        assert_eq!(pick("/work/app22").as_deref(), Some("all"));
        assert_eq!(pick("/elsewhere"), None);
    }

    #[test]
    fn a_session_that_fell_back_to_full_access_is_caught() {
        let p = project("app", "/work/app");
        let s = Session {
            project: &p,
            title: "",
            model: "m",
            effort: "low",
            writable: Some(Path::new("/wt")),
        };
        let good = json!({"model": "m", "reasoningEffort": "low", "approvalPolicy": "on-request",
            "approvalsReviewer": "auto_review", "cwd": "/work/app",
            "sandbox": {"type": "workspaceWrite", "writableRoots": ["/wt"]}});
        assert_eq!(s.mismatches(&good), Vec::<String>::new());
        let mut bad = good.clone();
        bad["sandbox"] = json!({"type": "dangerFullAccess"});
        bad["approvalPolicy"] = json!("never");
        assert_eq!(s.mismatches(&bad).len(), 3);
        let mut wide = good;
        wide["sandbox"]["writableRoots"] = json!(["/wt", "/work/app"]);
        assert_eq!(s.mismatches(&wide).len(), 1);
    }

    #[test]
    fn temporary_folders_may_be_writable_but_nothing_else() {
        let p = project("app", "/work/app");
        let s = Session {
            project: &p,
            title: "",
            model: "m",
            effort: "low",
            writable: Some(Path::new("/wt")),
        };
        let with = |roots: Value| {
            let used = json!({"model": "m", "effort": "low", "approval_policy": "on-request",
                "cwd": "/work/app",
                "sandbox_policy": {"type": "workspace-write", "writable_roots": roots}});
            wrong_settings(&used, &s).len()
        };
        assert_eq!(
            with(json!([
                "/wt",
                "/private/tmp",
                "/private/var/folders/f3/x/T"
            ])),
            0
        );
        assert_eq!(with(json!(["/wt", "/private/tmp", "/work/app"])), 1);
        assert_eq!(with(json!(["/private/tmp"])), 1);
        assert_eq!(with(json!(["/wt", "/tmp/other-ticket"])), 1);
    }

    #[test]
    fn links_survive_spaces_and_chinese() {
        assert_eq!(url_encode("a b&c/中"), "a%20b%26c%2F%E4%B8%AD");
    }

    #[test]
    fn a_half_written_last_line_is_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("a.jsonl");
        std::fs::write(&f, "{\"a\":1}\n{\"b\":").unwrap();
        assert_eq!(records(&f).unwrap().len(), 1);
    }

    #[test]
    fn the_session_id_is_the_end_of_the_file_name() {
        let id = "01a2a469-ebbb-7ba0-b726-0dc7aaf9edab";
        let p = format!("/x/rollout-2026-12-24T04-38-54-{id}.jsonl");
        assert_eq!(session_id_of(Path::new(&p)).as_deref(), Some(id));
    }
}
