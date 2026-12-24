use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

pub struct Bench {
    _dir: tempfile::TempDir,
    pub repo: PathBuf,
    pub home: PathBuf,
}

pub struct Said {
    pub code: i32,
    pub text: String,
}

impl Said {
    pub fn from(out: Output) -> Self {
        Self {
            code: out.status.code().unwrap(),
            text: String::from_utf8_lossy(&[out.stdout, out.stderr].concat()).into_owned(),
        }
    }

    #[track_caller]
    pub fn ok(self) -> String {
        assert_eq!(self.code, 0, "{}", self.text);
        self.text
    }

    #[track_caller]
    pub fn fails(self, why: &str) -> String {
        assert_eq!(self.code, 1, "{}", self.text);
        assert!(
            self.text.contains(why),
            "expected `{why}` in: {}",
            self.text
        );
        self.text
    }
}

const DONE: &str =
    "ID=$(printf '%s' \"$TITLE\" | cut -d' ' -f1); echo \"RESULT ticket=$ID status=done\"";

const CONFIG: &str = "
[gates.test]
run = 'echo run >> \"$GATE_LOG\"; test ! -f src/broken'
lock = 'machine'
";

fn fake() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/support/fake_codex.py")
}

impl Bench {
    pub fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().canonicalize().unwrap();
        let b = Self {
            repo: base.join("app"),
            home: base.join("home"),
            _dir: dir,
        };
        std::fs::create_dir_all(b.home.join("codex")).unwrap();
        std::fs::create_dir_all(b.repo.join("src")).unwrap();
        b.git(&["init", "--quiet", "-b", "main"]);
        b.git(&["config", "user.name", "t"]);
        b.git(&["config", "user.email", "t@example.com"]);
        b.write("arcgentic.toml", CONFIG);
        b.write("src/a.txt", "one\n");
        b.commit("start");
        b.state(json!({"threads": {}, "projects": [
            {"id": "p1", "name": "app", "roots": [{"path": b.repo}]}]}));
        b
    }

    pub fn state(&self, v: Value) {
        std::fs::write(self.home.join("codex/fake.json"), v.to_string()).unwrap();
    }

    pub fn read_state(&self) -> Value {
        serde_json::from_slice(&std::fs::read(self.home.join("codex/fake.json")).unwrap()).unwrap()
    }

    pub fn write(&self, file: &str, text: &str) {
        let path = self.repo.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    pub fn git(&self, args: &[&str]) -> String {
        let out = Command::new("git")
            .args(args)
            .current_dir(&self.repo)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}: {out:?}");
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    }

    pub fn commit(&self, message: &str) {
        self.git(&["add", "--all"]);
        self.git(&["commit", "--quiet", "-m", message]);
    }

    /// What the model does when the app runs a round, in its worktree.
    pub fn worker(&self, script: &str) {
        std::fs::write(
            self.home.join("codex/worker.sh"),
            format!("{script}\n{DONE}\n"),
        )
        .unwrap();
    }

    pub fn flag(&self, name: &str) {
        std::fs::write(self.home.join("codex").join(name), "").unwrap();
    }

    pub fn ticket(&self, id: &str, front: &str) {
        self.write(
            &format!("docs/tickets/{id}.md"),
            &format!(
                "---\nid: {id}\ntitle: Change {id}\n{front}\n---\n\n## Background\nx\n\
                 ## Read first\nx\n## Do\nx\n## Do not\nx\n## Acceptance\nx\n"
            ),
        );
    }

    pub fn codex_ticket(&self, id: &str, path: &str) {
        self.ticket(
            id,
            &format!(
                "to: codex\nmodel: m\neffort: low\nbase: main\npaths: [\"{path}\"]\ngates: [test]"
            ),
        );
    }

    /// The button the app shows on the queue of a session the user has stopped.
    pub fn press_resume(&self) {
        let done = Command::new(fake())
            .args(["resume", &self.thread()])
            .env("CODEX_HOME", self.home.join("codex"))
            .status();
        assert!(done.unwrap().success());
    }

    /// What the user does with a session that looks finished.
    pub fn archive(&self) {
        let name = format!("rollout-2026-12-24T00-00-00-{}.jsonl", self.thread());
        let codex = self.home.join("codex");
        std::fs::create_dir_all(codex.join("archived_sessions")).unwrap();
        std::fs::rename(
            codex.join("sessions/2026/12/24").join(&name),
            codex.join("archived_sessions").join(&name),
        )
        .unwrap();
    }

    /// Everything the session was ever told, and what is still queued for it.
    pub fn delivered(&self) -> (String, usize) {
        let name = format!("rollout-2026-12-24T00-00-00-{}.jsonl", self.thread());
        let file = self.home.join("codex/sessions/2026/12/24").join(name);
        let queue = self.read_state()["threads"][self.thread()]["queue"].clone();
        (
            std::fs::read_to_string(file).unwrap_or_default(),
            queue.as_array().unwrap().len(),
        )
    }

    pub fn command(&self, session: Option<(&str, &str)>) -> Command {
        let fake = fake();
        let mut c = Command::new(env!("CARGO_BIN_EXE_arcgentic"));
        c.current_dir(&self.repo)
            .env_remove("CLAUDE_CODE_SESSION_ID")
            .env_remove("CODEX_THREAD_ID")
            .env("ARCGENTIC_HOME", self.home.join("data"))
            .env("ARCGENTIC_CODEX_BIN", &fake)
            .env("ARCGENTIC_OPEN", &fake)
            .env("ARCGENTIC_OSASCRIPT", &fake)
            .env("ARCGENTIC_LEAD_PAUSE", "1")
            .env("CODEX_HOME", self.home.join("codex"))
            .env("CLAUDE_CONFIG_DIR", self.home.join("claude"))
            .env("GATE_LOG", self.home.join("gate.log"));
        if let Some((name, id)) = session {
            c.env(name, id);
        }
        c
    }

    pub fn run(&self, args: &[&str]) -> Said {
        Said::from(self.command(None).args(args).output().unwrap())
    }

    /// For a session whose queue the app holds: no point in waiting long for a start.
    pub fn run_held(&self, args: &[&str]) -> Said {
        let mut c = self.command(None);
        c.env("ARCGENTIC_START_LIMIT", "1");
        Said::from(c.args(args).output().unwrap())
    }

    pub fn run_as(&self, session: (&str, &str), args: &[&str]) -> Said {
        Said::from(self.command(Some(session)).args(args).output().unwrap())
    }

    pub fn gate_runs(&self) -> usize {
        std::fs::read_to_string(self.home.join("gate.log"))
            .unwrap_or_default()
            .lines()
            .count()
    }

    pub fn links(&self) -> String {
        std::fs::read_to_string(self.home.join("codex/links.log")).unwrap_or_default()
    }

    /// The notifications the user got, one per line.
    pub fn notes(&self) -> String {
        std::fs::read_to_string(self.home.join("codex/notes.log")).unwrap_or_default()
    }

    /// Something the app writes into a session's record.
    pub fn record(&self, thread: &str, event: Value) {
        let folder = self.home.join("codex/sessions/2026/12/24");
        std::fs::create_dir_all(&folder).unwrap();
        let mut file = std::fs::File::options()
            .create(true)
            .append(true)
            .open(folder.join(format!("rollout-2026-12-24T00-00-00-{thread}.jsonl")))
            .unwrap();
        writeln!(file, "{}", json!({"type": "event_msg", "payload": event})).unwrap();
    }

    /// A Codex session of the user's, which can lead.
    pub fn lead(&self, thread: &str) {
        let mut state = self.read_state();
        state["threads"][thread] = json!({"cwd": self.repo, "roots": [], "queue": [],
            "model": "m", "effort": "low", "permissions": ":workspace",
            "approvalPolicy": "on-request", "approvalsReviewer": "auto_review"});
        self.state(state);
    }

    /// The only thread there is.
    pub fn thread(&self) -> String {
        let s = self.read_state();
        let threads = s["threads"].as_object().unwrap();
        assert_eq!(threads.len(), 1);
        threads.keys().next().unwrap().clone()
    }

    pub fn nothing_was_left_behind(&self) {
        assert_eq!(self.git(&["worktree", "list"]).lines().count(), 1);
        assert_eq!(self.git(&["branch", "--list", "ticket/*"]), "");
        assert!(self.read_state()["threads"].as_object().unwrap().is_empty());
        assert!(self.run(&["status"]).ok().contains("No tickets"));
    }

    pub fn eventually(&self, what: &str, check: impl Fn() -> bool) {
        let end = Instant::now() + Duration::from_secs(15);
        while !check() {
            assert!(Instant::now() < end, "never happened: {what}");
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}
