use std::fs;
use std::path::Path;
use std::process::Command;

use serde_json::json;

#[test]
fn accepted_tickets_warn_about_a_running_lower_reservation() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let repo = root.join("app");
    let codex = root.join("codex");
    fs::create_dir_all(repo.join("docs/tickets")).unwrap();
    fs::create_dir(&codex).unwrap();
    fs::write(
        codex.join("fake.json"),
        json!({"threads": {}, "projects": [{"id":"p1","name":"app","roots":[{"path":repo}]}]})
            .to_string(),
    )
    .unwrap();
    let fake = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/support/fake_codex.py");
    let run = |program: &str, args: &[&str]| {
        let out = Command::new(program)
            .current_dir(&repo)
            .env_remove("CLAUDE_CODE_SESSION_ID")
            .env_remove("CODEX_THREAD_ID")
            .env("ARCGENTIC_HOME", root.join("data"))
            .env("ARCGENTIC_CODEX_BIN", &fake)
            .env("ARCGENTIC_OPEN", &fake)
            .env("CODEX_HOME", &codex)
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}: {out:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    let arc = |args: &[&str]| run(env!("CARGO_BIN_EXE_arcgentic"), args);
    run("git", &["init", "-b", "main"]);
    run("git", &["config", "user.name", "t"]);
    run("git", &["config", "user.email", "t@example.com"]);
    fs::write(repo.join("arcgentic.toml"), "[gates.test]\nrun = 'true'\n").unwrap();
    run("git", &["add", "arcgentic.toml"]);
    run("git", &["commit", "-m", "start"]);
    assert_eq!(arc(&["merge-plan"]), "No accepted tickets.\n");
    for (id, number) in [("T-001", 10), ("T-002", 9), ("T-003", 8)] {
        fs::write(
            repo.join(format!("docs/tickets/{id}.md")),
            format!("---\nid: {id}\ntitle: Change {id}\nto: codex\nmodel: m\neffort: low\n\
                base: main\npaths: [{id}.txt]\ngates: [test]\nreserves: {{ migration: {number} }}\n---\n\
                ## Background\nx\n## Read first\nx\n## Do\nx\n## Do not\nx\n## Acceptance\nx\n"),
        ).unwrap();
        let worker = codex.join("worker.sh");
        if number == 8 {
            fs::remove_file(worker).unwrap();
            arc(&["dispatch", id]);
        } else {
            fs::write(
                worker,
                format!("echo change > {id}.txt\necho RESULT ticket={id} status=done\n"),
            )
            .unwrap();
            arc(&["dispatch", id]);
            arc(&["collect", id]);
            arc(&["accept", id]);
        }
    }
    let warning =
        "   Warning: T-003 (running) [migration 8]; merging now puts the numbers out of order.";
    assert_eq!(
        arc(&["merge-plan"]),
        format!(
            "Merge in this order:\n1. T-002 Change T-002 [migration 9]\n{warning}\n2. T-001 Change T-001 [migration 10]\n{warning}\n"
        )
    );
}
