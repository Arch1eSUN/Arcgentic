//! The whole life of a ticket against a stand-in for the Codex app.

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

struct Bench {
    _dir: tempfile::TempDir,
    repo: PathBuf,
    home: PathBuf,
}

struct Said {
    code: i32,
    text: String,
}

impl Said {
    fn from(out: Output) -> Self {
        Self {
            code: out.status.code().unwrap(),
            text: String::from_utf8_lossy(&[out.stdout, out.stderr].concat()).into_owned(),
        }
    }

    #[track_caller]
    fn ok(self) -> String {
        assert_eq!(self.code, 0, "{}", self.text);
        self.text
    }

    #[track_caller]
    fn fails(self, why: &str) -> String {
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
    fn new() -> Self {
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

    fn state(&self, v: Value) {
        std::fs::write(self.home.join("codex/fake.json"), v.to_string()).unwrap();
    }

    fn read_state(&self) -> Value {
        serde_json::from_slice(&std::fs::read(self.home.join("codex/fake.json")).unwrap()).unwrap()
    }

    fn write(&self, file: &str, text: &str) {
        let path = self.repo.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn git(&self, args: &[&str]) -> String {
        let out = Command::new("git")
            .args(args)
            .current_dir(&self.repo)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}: {out:?}");
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    }

    fn commit(&self, message: &str) {
        self.git(&["add", "--all"]);
        self.git(&["commit", "--quiet", "-m", message]);
    }

    /// What the model does when the app runs a round, in its worktree.
    fn worker(&self, script: &str) {
        std::fs::write(
            self.home.join("codex/worker.sh"),
            format!("{script}\n{DONE}\n"),
        )
        .unwrap();
    }

    fn flag(&self, name: &str) {
        std::fs::write(self.home.join("codex").join(name), "").unwrap();
    }

    fn ticket(&self, id: &str, front: &str) {
        self.write(
            &format!("docs/tickets/{id}.md"),
            &format!(
                "---\nid: {id}\ntitle: Change {id}\n{front}\n---\n\n## Background\nx\n\
                 ## Read first\nx\n## Do\nx\n## Do not\nx\n## Acceptance\nx\n"
            ),
        );
    }

    fn codex_ticket(&self, id: &str, path: &str) {
        self.ticket(
            id,
            &format!(
                "to: codex\nmodel: m\neffort: low\nbase: main\npaths: [\"{path}\"]\ngates: [test]"
            ),
        );
    }

    /// The button the app shows on the queue of a session the user has stopped.
    fn press_resume(&self) {
        let done = Command::new(fake())
            .args(["resume", &self.thread()])
            .env("CODEX_HOME", self.home.join("codex"))
            .status();
        assert!(done.unwrap().success());
    }

    /// Everything the session was ever told, and what is still queued for it.
    fn delivered(&self) -> (String, usize) {
        let name = format!("rollout-2026-12-24T00-00-00-{}.jsonl", self.thread());
        let file = self.home.join("codex/sessions/2026/12/24").join(name);
        let queue = self.read_state()["threads"][self.thread()]["queue"].clone();
        (
            std::fs::read_to_string(file).unwrap_or_default(),
            queue.as_array().unwrap().len(),
        )
    }

    fn command(&self, session: Option<(&str, &str)>) -> Command {
        let fake = fake();
        let mut c = Command::new(env!("CARGO_BIN_EXE_arcgentic"));
        c.current_dir(&self.repo)
            .env_remove("CLAUDE_CODE_SESSION_ID")
            .env_remove("CODEX_THREAD_ID")
            .env("ARCGENTIC_HOME", self.home.join("data"))
            .env("ARCGENTIC_CODEX_BIN", &fake)
            .env("ARCGENTIC_OPEN", &fake)
            .env("CODEX_HOME", self.home.join("codex"))
            .env("CLAUDE_CONFIG_DIR", self.home.join("claude"))
            .env("GATE_LOG", self.home.join("gate.log"));
        if let Some((name, id)) = session {
            c.env(name, id);
        }
        c
    }

    fn run(&self, args: &[&str]) -> Said {
        Said::from(self.command(None).args(args).output().unwrap())
    }

    /// For a session whose queue the app holds: no point in waiting long for a start.
    fn run_held(&self, args: &[&str]) -> Said {
        let mut c = self.command(None);
        c.env("ARCGENTIC_START_LIMIT", "1");
        Said::from(c.args(args).output().unwrap())
    }

    fn run_as(&self, session: (&str, &str), args: &[&str]) -> Said {
        Said::from(self.command(Some(session)).args(args).output().unwrap())
    }

    fn gate_runs(&self) -> usize {
        std::fs::read_to_string(self.home.join("gate.log"))
            .unwrap_or_default()
            .lines()
            .count()
    }

    fn links(&self) -> String {
        std::fs::read_to_string(self.home.join("codex/links.log")).unwrap_or_default()
    }

    /// The only thread there is.
    fn thread(&self) -> String {
        let s = self.read_state();
        let threads = s["threads"].as_object().unwrap();
        assert_eq!(threads.len(), 1);
        threads.keys().next().unwrap().clone()
    }

    fn nothing_was_left_behind(&self) {
        assert_eq!(self.git(&["worktree", "list"]).lines().count(), 1);
        assert_eq!(self.git(&["branch", "--list", "ticket/*"]), "");
        assert!(self.read_state()["threads"].as_object().unwrap().is_empty());
        assert!(self.run(&["status"]).ok().contains("No tickets"));
    }

    fn eventually(&self, what: &str, check: impl Fn() -> bool) {
        let end = Instant::now() + Duration::from_secs(15);
        while !check() {
            assert!(Instant::now() < end, "never happened: {what}");
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

#[test]
fn a_ticket_goes_all_the_way_to_the_base_branch() {
    let b = Bench::new();
    b.codex_ticket("T-1", "src/**");
    b.worker("echo two > src/b.txt; git commit -q --allow-empty -m 'against the rules'");
    let said = b.run(&["dispatch", "T-1"]).ok();
    assert!(said.contains("running in Codex project \"app\""), "{said}");
    let state = b.read_state();
    let t = &state["threads"][b.thread()];
    assert_eq!(
        t["cwd"],
        json!(b.repo),
        "the session is filed by its folder"
    );
    assert_eq!(t["name"], "T-1 Change T-1");

    assert!(b.run(&["wait", "T-1"]).ok().contains("collect T-1"));
    b.run(&["accept", "T-1"]).fails("not delivered");
    let said = b.run(&["collect", "T-1"]).ok();
    assert!(said.contains("gate test: exit 0"), "{said}");
    b.run(&["merge", "T-1"]).fails("not accepted");
    b.run(&["accept", "T-1"]).ok();
    b.run(&["merge", "T-1"]).ok();

    assert_eq!(
        std::fs::read_to_string(b.repo.join("src/b.txt")).unwrap(),
        "two\n"
    );
    assert_eq!(b.git(&["log", "--format=%s", "-2"]), "Change T-1\nstart");
    assert!(b.git(&["log", "-1", "--format=%b"]).contains("Ticket: T-1"));
    assert_eq!(b.gate_runs(), 1, "the base did not move, so once is enough");
    assert_eq!(b.git(&["worktree", "list"]).lines().count(), 1);
    b.run(&["dispatch", "T-1"]).fails("already dispatched");
}

#[test]
fn a_rejected_delivery_goes_back_to_the_same_session() {
    let b = Bench::new();
    b.codex_ticket("T-1", "src/**");
    b.worker("echo x >> src/b.txt");
    b.run(&["dispatch", "T-1"]).ok();
    b.run(&["collect", "T-1"]).ok();
    let first = b.git(&["rev-parse", "ticket/T-1-change-t-1"]);
    b.worker("printf '%s' \"$MESSAGE\" > src/why.txt");
    b.run(&["reject", "T-1", "--text", "use tabs"]).ok();
    b.thread();
    b.run(&["collect", "T-1"]).ok();
    let second = b.git(&["rev-parse", "ticket/T-1-change-t-1"]);
    assert_ne!(first, second);
    assert!(
        b.git(&["show", "ticket/T-1-change-t-1:src/why.txt"])
            .contains("use tabs")
    );
    b.worker("echo y >> src/b.txt");
    b.run(&["reject", "T-1", "--text", "again"]).ok();
    b.run(&["collect", "T-1"]).ok();
    b.run(&["reject", "T-1", "--text", "and again"])
        .fails("tell the user");
}

#[test]
fn work_outside_the_tickets_paths_is_not_committed() {
    let b = Bench::new();
    b.codex_ticket("T-1", "src/**");
    b.worker("echo x > src/b.txt; echo x > other.txt; echo 'x = 1' >> arcgentic.toml");
    b.run(&["dispatch", "T-1"]).ok();
    let said = b
        .run(&["collect", "T-1"])
        .fails("outside the ticket's paths");
    assert!(
        said.contains("other.txt") && said.contains("arcgentic.toml"),
        "{said}"
    );
    assert_eq!(b.gate_runs(), 0);
    b.worker("rm other.txt; git checkout -q arcgentic.toml");
    b.run(&["send", "T-1", "--text", "put those back"]).ok();
    b.run(&["collect", "T-1"]).ok();
}

#[test]
fn a_failing_gate_cannot_be_accepted_and_a_baseline_needs_a_second_look() {
    let b = Bench::new();
    b.codex_ticket("T-1", "src/**");
    b.worker("touch src/broken");
    b.run(&["dispatch", "T-1"]).ok();
    assert!(
        b.run(&["collect", "T-1"])
            .ok()
            .contains("gate test: exit 1")
    );
    b.run(&["accept", "T-1"]).fails("gate `test` failed");
    b.worker("rm src/broken; echo '{}' > src/lint-baseline.json");
    b.run(&["reject", "T-1", "--text", "the gate fails"]).ok();
    assert!(
        b.run(&["collect", "T-1"])
            .ok()
            .contains("WARNING: src/lint-baseline.json")
    );
    b.run(&["accept", "T-1"]).fails("--allow-baseline");
    b.run(&["accept", "T-1", "--allow-baseline"]).ok();
}

#[test]
fn a_stopped_or_stuck_session_is_blocked_not_finished() {
    let b = Bench::new();
    b.codex_ticket("T-1", "src/**");
    b.worker("exit 9");
    std::fs::write(b.home.join("codex/user-says"), "use tabs").unwrap();
    b.run(&["dispatch", "T-1"]).ok();
    let said = b.run(&["wait", "T-1"]);
    assert_eq!(said.code, 3);
    assert!(
        said.text.contains("the user stopped the session"),
        "{}",
        said.text
    );
    b.run(&["collect", "T-1"]).fails("nothing to collect");
    b.worker("echo x > src/b.txt");
    let said = b.run_held(&["send", "T-1", "--text", "go on"]).ok();
    assert!(said.contains("until the user presses Resume"), "{said}");
    assert!(
        b.links()
            .ends_with(&format!("codex://threads/{}\n", b.thread()))
    );
    assert!(b.run(&["status"]).ok().contains("not started yet"));
    b.press_resume();
    assert_eq!(b.run(&["wait", "T-1"]).code, 0);
    let said = b.run(&["collect", "T-1"]).ok();
    assert!(
        said.contains("The user told the session: use tabs"),
        "{said}"
    );
}

#[test]
fn a_dispatch_that_cannot_work_leaves_nothing_behind() {
    let b = Bench::new();
    b.codex_ticket("T-1", "src/**");
    b.worker("true");
    b.flag("loses-settings");
    let said = b
        .run(&["dispatch", "T-1"])
        .fails("did not keep its settings");
    assert!(said.contains("dangerFullAccess"), "{said}");
    b.nothing_was_left_behind();
    b.state(json!({"threads": {}, "projects": []}));
    b.run(&["dispatch", "T-1"]).fails("Codex has no project");
    b.nothing_was_left_behind();
    assert_eq!(b.links(), "");
    b.run(&["project", "add"]).ok();
    b.run(&["project", "add"]).fails("already belongs");
    assert!(b.run(&["project", "show"]).ok().contains("\"app\""));
}

#[test]
fn a_worker_may_not_dispatch_or_judge() {
    let b = Bench::new();
    b.codex_ticket("T-1", "src/**");
    b.worker("echo x > src/b.txt");
    b.run(&["dispatch", "T-1"]).ok();
    let thread = b.thread();
    for args in [
        &["collect", "T-1"][..],
        &["accept", "T-1"],
        &["cancel", "T-1"],
    ] {
        b.run_as(("CODEX_THREAD_ID", &thread), args)
            .fails("only the lead");
    }
    b.run_as(("CODEX_THREAD_ID", &thread), &["status"]).ok();
}

#[test]
fn when_the_base_moved_the_gates_run_again_on_the_new_commit() {
    let b = Bench::new();
    b.codex_ticket("T-1", "src/one/**");
    b.codex_ticket("T-2", "src/two/**");
    b.worker("D=$(printf '%s' \"$TITLE\" | grep -q T-1 && echo one || echo two); mkdir -p src/$D; echo x > src/$D/f");
    b.run(&["dispatch", "T-1"]).ok();
    b.run(&["dispatch", "T-2"]).ok();
    for id in ["T-1", "T-2"] {
        b.run(&["collect", id]).ok();
        b.run(&["accept", id]).ok();
    }
    b.run(&["merge", "T-1"]).ok();
    assert_eq!(b.gate_runs(), 2);
    assert!(b.run(&["merge", "T-2"]).ok().contains("gates passed again"));
    assert_eq!(b.gate_runs(), 3);
    assert_eq!(
        b.git(&["log", "--format=%s"]),
        "Change T-2\nChange T-1\nstart"
    );
}

#[test]
fn gates_of_two_tickets_overlap_unless_they_share_a_lock() {
    for (lock, order) in [
        ("", ["start", "start", "end", "end"]),
        ("lock = 'machine'", ["start", "end", "start", "end"]),
    ] {
        let b = Bench::new();
        b.write(
            "arcgentic.toml",
            &format!(
                "[gates.test]\nrun = 'echo start >> \"$GATE_LOG\"; sleep 1; echo end >> \"$GATE_LOG\"'\n{lock}\n"
            ),
        );
        b.commit("slow gate");
        b.codex_ticket("T-1", "src/one/**");
        b.codex_ticket("T-2", "src/two/**");
        b.worker("mkdir -p src/one src/two; echo x > src/$(echo \"$TITLE\" | grep -q T-1 && echo one || echo two)/f");
        b.run(&["dispatch", "T-1"]).ok();
        b.run(&["dispatch", "T-2"]).ok();
        let both = ["T-1", "T-2"].map(|id| {
            let mut c = b.command(None);
            c.args(["collect", id]);
            std::thread::spawn(move || Said::from(c.output().unwrap()))
        });
        for t in both {
            t.join().unwrap().ok();
        }
        let log = std::fs::read_to_string(b.home.join("gate.log")).unwrap();
        assert_eq!(log.lines().collect::<Vec<_>>(), order, "{lock}");
    }
}

#[test]
fn a_conflict_goes_back_to_the_session_that_knows_the_code() {
    let b = Bench::new();
    b.codex_ticket("T-1", "src/**");
    b.worker("echo theirs > src/a.txt");
    b.run(&["dispatch", "T-1"]).ok();
    b.run(&["collect", "T-1"]).ok();
    b.run(&["accept", "T-1"]).ok();
    b.write("src/a.txt", "ours\n");
    b.commit("meanwhile");
    b.run(&["merge", "T-1"])
        .fails("conflicts with the new base in src/a.txt");
    assert_eq!(b.git(&["log", "-1", "--format=%s"]), "meanwhile");
    b.worker("true");
    b.run(&["send", "T-1", "--text", "resolve it"]).ok();
    b.run(&["collect", "T-1"])
        .fails("conflict markers are left");
    b.worker("echo both > src/a.txt");
    b.run(&["send", "T-1", "--text", "the markers are still there"])
        .ok();
    b.run(&["collect", "T-1"]).ok();
    b.run(&["accept", "T-1"]).ok();
    b.run(&["merge", "T-1"]).ok();
    assert_eq!(
        std::fs::read_to_string(b.repo.join("src/a.txt")).unwrap(),
        "both\n"
    );
}

#[test]
fn a_changed_ticket_reaches_the_same_session_as_a_new_revision() {
    let b = Bench::new();
    b.codex_ticket("T-1", "src/**");
    b.worker("echo x >> src/b.txt");
    b.run(&["dispatch", "T-1"]).ok();
    b.run(&["revise", "T-1"]).fails("has not changed");
    let file = b.repo.join("docs/tickets/T-1.md");
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, text.replace("## Do\nx", "## Do\nsomething else")).unwrap();
    b.run(&["revise", "T-1"]).ok();
    b.thread();
    let said = b.run(&["status", "T-1"]).ok();
    assert!(said.contains("revision 2"), "{said}");
}

#[test]
fn an_uncollected_ticket_is_only_thrown_away_on_purpose() {
    let b = Bench::new();
    b.codex_ticket("T-1", "src/**");
    b.worker("echo x > src/b.txt");
    b.run(&["dispatch", "T-1"]).ok();
    b.run(&["clean", "T-1"]).fails("cancel or merge it first");
    b.run(&["cancel", "T-1"]).ok();
    b.run(&["clean", "T-1"]).fails("uncommitted changes");
    b.run(&["dispatch", "T-1"])
        .fails("run `arcgentic clean T-1`");
    b.run(&["clean", "T-1", "--force"]).ok();
    b.run(&["dispatch", "T-1"]).ok();
}

#[test]
fn an_app_that_does_not_start_the_session_is_reported() {
    let b = Bench::new();
    b.codex_ticket("T-1", "src/**");
    b.worker("echo x > src/b.txt");
    b.flag("app-is-deaf");
    let out = b
        .command(None)
        .env("ARCGENTIC_START_LIMIT", "2")
        .args(["dispatch", "T-1"])
        .output()
        .unwrap();
    Said::from(out).fails("did not start");
    assert_eq!(
        b.links().lines().count(),
        2,
        "it wakes the app a second time"
    );
    assert_eq!(b.delivered().1, 0, "the next message would arrive on top");
    std::fs::remove_file(b.home.join("codex/app-is-deaf")).unwrap();
    b.run(&["send", "T-1", "--text", "start now"]).ok();
    b.run(&["collect", "T-1"]).ok();
}

#[test]
fn a_message_the_app_holds_back_is_replaced_or_withdrawn() {
    let b = Bench::new();
    b.codex_ticket("T-1", "src/**");
    b.worker("exit 9");
    b.run(&["dispatch", "T-1"]).ok();
    b.run_held(&["send", "T-1", "--text", "use spaces"]).ok();
    b.ticket(
        "T-1",
        "to: codex\nmodel: m\neffort: low\nbase: main\npaths: [\"src/**\", \"docs/new.md\"]\ngates: [test]",
    );
    b.run_held(&["revise", "T-1"]).ok();
    assert_eq!(b.delivered().1, 1, "only the newest version is waiting");
    b.press_resume();
    let (said, waiting) = b.delivered();
    assert!(
        !said.contains("use spaces") && said.contains("round 3"),
        "{said}"
    );
    assert_eq!(waiting, 0);

    b.run_held(&["send", "T-1", "--text", "once more"]).ok();
    let out = b.run(&["cancel", "T-1"]).ok();
    assert!(out.contains("taken back"), "{out}");
    b.press_resume();
    assert!(
        !b.delivered().0.contains("once more"),
        "a cancelled ticket ran"
    );
}

#[test]
fn the_other_vendor_reviews_the_diff_without_the_builders_story() {
    let b = Bench::new();
    b.ticket(
        "T-1",
        "to: claude\nbase: main\npaths: [\"src/**\"]\ngates: [test]",
    );
    b.run(&["dispatch", "T-1"]).ok();
    // The user presses send, and the Claude session does the work.
    let link = b.links();
    assert!(link.starts_with("claude://code/new?q="), "{link}");
    let row = b.run(&["status", "T-1"]).ok();
    assert!(row.contains("not started yet"), "{row}");
    let dir = row
        .lines()
        .find_map(|l| l.strip_prefix("worktree: "))
        .unwrap();
    std::fs::write(Path::new(dir).join("src/b.txt"), "NEW LINE\n").unwrap();
    let reference = link.split("ref%20").nth(1).unwrap()[..32].to_string();
    let folder = b.home.join("claude/projects/-app");
    std::fs::create_dir_all(&folder).unwrap();
    let records = [
        json!({"type": "user", "message": {"content": format!("do (ref {reference})")}}),
        json!({"type": "assistant", "timestamp": "2026-12-24T00:00:00.000Z", "message": {
            "model": "claude-x", "stop_reason": "end_turn",
            "content": [{"type": "text", "text": "MY STORY\nRESULT ticket=T-1 status=done"}]}}),
    ];
    std::fs::write(
        folder.join("0b7e2f8c-0000-4000-8000-000000000001.jsonl"),
        records.map(|r| r.to_string()).join("\n"),
    )
    .unwrap();
    assert!(b.run(&["collect", "T-1"]).ok().contains("claude-x"));

    b.ticket(
        "R-1",
        "kind: review\nto: codex\nmodel: m\neffort: low\nreview_of: T-1",
    );
    b.worker("cat \"$(printf '%s' \"$MESSAGE\" | sed -n 's/.*what it says: //p')\"");
    b.run(&["dispatch", "R-1"]).ok();
    let state = b.read_state();
    assert_eq!(state["threads"][b.thread()]["permissions"], ":read-only");
    let said = b.run(&["collect", "R-1"]).ok();
    assert!(
        said.contains("+NEW LINE") && said.contains("- test: exit 0"),
        "{said}"
    );
    assert!(!said.contains("MY STORY"), "{said}");
    b.run(&["accept", "R-1"]).fails("no commit to accept");
}

#[test]
fn an_open_claude_session_is_handed_the_ticket_without_a_click() {
    let b = Bench::new();
    b.ticket(
        "T-1",
        "to: claude\nbase: main\npaths: [\"src/**\"]\ngates: [test]",
    );
    let worker = (
        "CLAUDE_CODE_SESSION_ID",
        "0b7e2f8c-0000-4000-8000-000000000002",
    );
    b.run(&["next"])
        .fails("only works inside a Claude Code session");
    let waiting = b
        .command(Some(worker))
        .arg("next")
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    std::thread::sleep(Duration::from_millis(500));
    let said = b.run(&["dispatch", "T-1"]).ok();
    assert!(said.contains("went to the open Claude session"), "{said}");
    let got = Said::from(waiting.wait_with_output().unwrap()).ok();
    assert!(got.contains("Ticket T-1, round 1"), "{got}");
    assert_eq!(b.links(), "");
    b.run_as(worker, &["accept", "T-1"]).fails("only the lead");
}

#[test]
fn a_codex_lead_gets_a_message_when_its_ticket_is_finished() {
    let b = Bench::new();
    let lead = "0b7e2f8c-0000-7000-8000-000000000003";
    b.codex_ticket("T-1", "src/**");
    b.worker("echo x > src/b.txt");
    let mut state = b.read_state();
    state["threads"][lead] = json!({"cwd": b.repo, "roots": [], "queue": [], "model": "m",
        "effort": "low", "permissions": ":read-only", "approvalPolicy": "never",
        "approvalsReviewer": "user"});
    b.state(state);
    b.run_as(("CODEX_THREAD_ID", lead), &["dispatch", "T-1"])
        .ok();
    let record = b
        .home
        .join("codex/sessions/2026/12/24")
        .join(format!("rollout-2026-12-24T00-00-00-{lead}.jsonl"));
    b.eventually("the lead is told", || {
        std::fs::read_to_string(&record).is_ok_and(|r| r.contains("T-1 is finished"))
    });
}

/// Calls tools the way Codex does: one process, one request per line.
struct Mcp {
    child: std::process::Child,
    lines: std::io::Lines<std::io::BufReader<std::process::ChildStdout>>,
}

impl Mcp {
    fn start(b: &Bench) -> Self {
        let mut child = b
            .command(None)
            .args(["mcp", "serve"])
            .current_dir("/")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let lines = std::io::BufReader::new(child.stdout.take().unwrap()).lines();
        let mut m = Self { child, lines };
        m.ask(
            "initialize",
            json!({"protocolVersion": "2025-06-18", "capabilities": {},
                   "clientInfo": {"name": "t", "version": "0"}}),
        );
        m.say(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        m
    }

    fn say(&mut self, message: Value) {
        writeln!(self.child.stdin.as_mut().unwrap(), "{message}").unwrap();
    }

    fn ask(&mut self, method: &str, params: Value) -> Value {
        self.say(json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}));
        let answer: Value = serde_json::from_str(&self.lines.next().unwrap().unwrap()).unwrap();
        assert!(answer.get("error").is_none(), "{answer}");
        answer["result"].clone()
    }

    /// (it failed, what it said)
    fn call(&mut self, session: Option<&str>, tool: &str, arguments: Value) -> (bool, String) {
        let meta = session.map_or(
            json!({}),
            |s| json!({"x-codex-turn-metadata": {"thread_id": s}}),
        );
        let r = self.ask(
            "tools/call",
            json!({"name": tool, "arguments": arguments, "_meta": meta}),
        );
        let said = r["content"][0]["text"].as_str().unwrap().to_string();
        (r["isError"] == true, said)
    }
}

impl Drop for Mcp {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn a_codex_lead_does_the_whole_ticket_with_tools() {
    let b = Bench::new();
    b.codex_ticket("T-1", "src/**");
    // Only the worker works; the lead's own turn starts when it is told the result.
    b.worker("case \"$MESSAGE\" in Ticket*) echo x > src/b.txt;; esac");
    let mut s = b.read_state();
    s["threads"]["lead"] = json!({"cwd": b.repo, "roots": [], "queue": [], "model": "m",
        "effort": "low", "permissions": ":workspace", "approvalPolicy": "on-request",
        "approvalsReviewer": "auto_review"});
    b.state(s);
    let mut m = Mcp::start(&b);
    let on = json!({"folder": b.repo, "ticket": "T-1"});

    let (failed, said) = m.call(None, "dispatch", on.clone());
    assert!(failed && said.contains("which session"), "{said}");

    let (failed, said) = m.call(Some("lead"), "dispatch", on.clone());
    assert!(!failed && said.contains("do not wait or poll"), "{said}");
    let record = b
        .home
        .join("codex/sessions/2026/12/24/rollout-2026-12-24T00-00-00-lead.jsonl");
    b.eventually("the lead session is told", || {
        std::fs::read_to_string(&record).is_ok_and(|t| t.contains("T-1 is finished"))
    });

    // The worker has the same tools in its session, but may not use these.
    let s = b.read_state();
    let threads = s["threads"].as_object().unwrap();
    let worker = threads.keys().find(|k| *k != "lead").unwrap();
    let (failed, said) = m.call(Some(worker), "collect", on.clone());
    assert!(failed && said.contains("only the lead"), "{said}");

    for tool in ["collect", "accept", "merge"] {
        let (failed, said) = m.call(Some("lead"), tool, on.clone());
        assert!(!failed, "{tool}: {said}");
    }
    assert_eq!(b.git(&["show", "main:src/b.txt"]), "x");
}

#[test]
fn the_tools_are_added_to_a_config_without_touching_the_rest() {
    let b = Bench::new();
    let file = b.repo.join(".codex/config.toml");
    let before = "# mine\nmodel = \"m\"\n\n[mcp_servers.other]\ncommand = \"x\"\n";
    b.write(".codex/config.toml", before);
    b.run(&["mcp", "install"]).ok();
    let now = std::fs::read_to_string(&file).unwrap();
    assert!(now.starts_with(before), "{now}");
    assert!(
        now.contains("[mcp_servers.arcgentic]\n") && now.contains("args = [\"mcp\", \"serve\"]")
    );
    assert!(b.run(&["mcp", "install"]).ok().contains("Already"));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), now);

    std::fs::write(&file, now.replace("3600", "5")).unwrap();
    b.run(&["mcp", "install"]).fails("remove that section");
    std::fs::write(&file, "mcp_servers = {}\n").unwrap();
    b.run(&["mcp", "install"]).fails("by hand");
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "mcp_servers = {}\n"
    );
    b.run(&["mcp", "install", "--global"]).ok();
    assert!(b.home.join("codex/config.toml").exists());
}
