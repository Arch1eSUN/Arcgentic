//! What someone who comes from arcgentic 2.x runs into.

#[allow(dead_code)]
mod bench;

use std::path::Path;
use std::process::Command;

use bench::{Bench, Said};

const STATE: &str = ".agentic-rounds/state.yaml";

/// The shape 2.x wrote, halfway through a round that was sent back.
const NEEDS_FIX: &str = r#"
schema_version: '0.1'
project:
  name: app
  root: /somewhere/app
  round_naming: phase.round
  paths: {plans_dir: docs/plans, audits_dir: docs/audits}
  verification_command: 'make check && echo "ok"'
  arcgentic_v2:
    host: codex
    project_plan:
      phases:
      - id: P1
        rounds:
        - {id: R1, status: passed}
        - {id: R2, status: active, handoff: docs/plans/R2.md}
        - {id: R3, handoff: docs/plans/R3.md}
      - id: P2
        rounds:
        - {id: R4}
current_round:
  id: R2
  state: needs_fix
  state_history: []
  handoff_doc: {path: docs/plans/R2.md, commit: 1234567}
  dev_commits: [caf344e65e3b8ee06fa2b0463d0fda150bd9f7b9]
  self_audit_doc: {path: docs/audits/R2-self-audit.md}
  audit_verdict:
    path: docs/audits/R2.md
    outcome: NEEDS_FIX
    findings:
    - id: F1
      priority: P1
      summary: The importer drops the last row
      evidence: src/import.py:40
      recommended_fix: Flush the buffer at the end
      verification: Import a file with one row
    - {id: F2, priority: P3, summary: Typo in the help}
states:
  needs_fix: {next: [fix_in_progress]}
  closed: {next: []}
mandates:
- {id: M1, version: 1, location: 'CLAUDE.md#section-8'}
lessons:
- {id: L1, name: flush, streak: 2}
active_debts: {p0: 0, p1: 0, p2: 1, p3: 2}
"#;

fn old_project(state: &str) -> Bench {
    let b = Bench::new();
    b.git(&["rm", "--quiet", "arcgentic.toml"]);
    b.write("docs/plans/R2.md", "# Import large files\n\nText.\n");
    b.write("docs/audits/R2.md", "# Verdict\n");
    b.write("CLAUDE.md", "rules\n");
    b.write(".gitignore", ".agentic-rounds/\n");
    b.commit("a 2.x project");
    b.write("docs/audits/R2-self-audit.md", "not committed\n");
    b.write(STATE, state);
    b
}

#[test]
fn an_unfinished_round_becomes_a_ticket_draft() {
    let b = old_project(NEEDS_FIX);
    let said = b.run(&["migrate"]).ok();
    let file = b.repo.join("docs/tickets/T-001-r2-import-large-files.md");
    let draft = std::fs::read_to_string(&file).expect(&said);
    for part in [
        "title: \"R2: Import large files\"",
        "to: codex",
        "gates: [check]",
        "2.x round R2, which stood at `needs_fix`",
        "caf344e65e3b8ee06fa2b0463d0fda150bd9f7b9",
        "- `docs/plans/R2.md`",
        "- `docs/audits/R2.md`",
        "- `CLAUDE.md#section-8`",
        "- F1 (P1): The importer drops the last row (src/import.py:40). Flush the buffer at the end",
        "- F2 (P3): Typo in the help",
        "- F1: Import a file with one row",
    ] {
        assert!(draft.contains(part), "no `{part}` in:\n{draft}");
    }
    // The old check became a gate, word for word.
    let config = std::fs::read_to_string(b.repo.join("arcgentic.toml")).unwrap();
    let config: toml::Table = toml::from_str(&config).unwrap();
    assert_eq!(
        config["gates"]["check"]["run"].as_str(),
        Some("make check && echo \"ok\"")
    );
    // What it cannot decide or carry over, it says.
    for part in [
        "docs/audits/R2-self-audit.md",
        "R3 (docs/plans/R3.md), R4",
        "1 lesson, 1 mandate, 3 debts",
        "ticket check T-001",
    ] {
        assert!(said.contains(part), "no `{part}` in:\n{said}");
    }
    assert!(!said.contains("R1"), "{said}");
    assert_eq!(
        std::fs::read_to_string(b.repo.join(STATE)).unwrap(),
        NEEDS_FIX
    );

    // The lead still has to decide what is open, and running it again changes nothing.
    b.commit("configure arcgentic");
    let said = b.run(&["ticket", "check", "T-001"]);
    assert!(
        said.text.contains("Do not") && said.text.contains("`paths`"),
        "{}",
        said.text
    );
    let said = b.run(&["migrate"]).fails("already a ticket");
    assert!(said.contains("T-001"), "{said}");
}

#[test]
fn an_existing_configuration_is_kept() {
    let b = old_project(NEEDS_FIX);
    b.write("arcgentic.toml", "[gates.mine]\nrun = 'true'\n");
    let said = b.run(&["migrate", "--to", "claude"]).ok();
    let config = std::fs::read_to_string(b.repo.join("arcgentic.toml")).unwrap();
    assert_eq!(config, "[gates.mine]\nrun = 'true'\n");
    assert!(said.contains("make check"), "{said}");
    let draft = std::fs::read_to_string(b.repo.join("docs/tickets/T-001-r2-import-large-files.md"));
    assert!(draft.unwrap().contains("to: claude"));
}

#[test]
fn a_finished_round_needs_no_ticket() {
    let nameless = NEEDS_FIX.replace("  id: R2\n", "  id: ''\n");
    for state in [
        NEEDS_FIX.replace("state: needs_fix", "state: closed"),
        NEEDS_FIX.replace("state: needs_fix", "state: passed"),
        nameless,
    ] {
        let b = old_project(&state);
        let said = b.run(&["migrate"]).ok();
        assert!(said.contains("No unfinished round"), "{said}");
        assert!(!b.repo.join("docs/tickets").exists());
        assert!(b.repo.join("arcgentic.toml").exists());
    }
}

#[test]
fn it_says_what_is_missing_instead_of_guessing() {
    let b = old_project("");
    std::fs::remove_file(b.repo.join(STATE)).unwrap();
    b.run(&["migrate"]).fails("no 2.x state file");

    let b = old_project(&NEEDS_FIX.replace("    host: codex\n", ""));
    b.run(&["migrate"]).fails("--to");
    assert!(
        !b.repo.join("arcgentic.toml").exists(),
        "a refusal writes nothing"
    );

    let b = old_project("current_round: [");
    b.run(&["migrate"]).fails(STATE);
}

#[test]
fn skills_2x_copied_into_codex_are_pointed_out() {
    let b = old_project(NEEDS_FIX);
    let skills = b.home.join("codex/skills");
    for name in ["arcgentic", "arcgentic-plan-round", "someone-elses"] {
        std::fs::create_dir_all(skills.join(name)).unwrap();
    }
    let said = b.run(&["migrate"]).ok();
    assert!(said.contains("skills/arcgentic-plan-round"), "{said}");
    assert!(!said.contains("someone-elses"), "{said}");
    assert!(skills.join("arcgentic").exists(), "it only points them out");
}

#[test]
fn a_command_that_is_gone_names_what_replaced_it() {
    let b = Bench::new();
    for (old, now) in [
        ("plan-round-impl", "arcgentic ticket new"),
        ("v2-dispatch-role", "arcgentic dispatch"),
        ("quality-gate-enforce", "arcgentic gate"),
        ("codify-lesson", "arcgentic lesson"),
        ("agency-roster", "arcgentic<3"),
        ("install-codex-local", "plugin marketplace add"),
    ] {
        let said = b.run(&[old, "--state", "x"]);
        assert_eq!(said.code, 2, "{}", said.text);
        assert!(said.text.contains(now), "{old}: {}", said.text);
    }
    // A plain typo is still answered by the argument parser.
    let said = b.run(&["statsu"]);
    assert!(
        said.code == 2 && said.text.contains("status"),
        "{}",
        said.text
    );
}

fn refs(dir: &Path, args: &[&str]) -> Said {
    let out = Command::new(env!("CARGO_BIN_EXE_arcgentic"))
        .arg("track-refs")
        .args(args)
        .current_dir(dir)
        .output();
    Said::from(out.unwrap())
}

/// The commands and the file format are the ones of 2.x, so an existing index goes on.
#[test]
fn track_refs_keeps_the_2x_index() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("references/tool");
    std::fs::create_dir_all(repo.join("src")).unwrap();
    std::fs::write(repo.join("README.md"), "\n# A tool\n").unwrap();
    std::fs::write(repo.join("src/a.py"), "").unwrap();
    std::fs::write(repo.join("LICENSE"), "MIT License\n").unwrap();
    let of = |evidence| {
        let from = [
            "references/tool",
            "--owner-repo",
            "me/tool",
            "--round",
            "R1",
        ];
        [&from[..], &["--usage-evidence", evidence]].concat()
    };
    let add = |evidence| refs(dir.path(), &[&["add"], &of(evidence)[..]].concat());

    let block = "### `me/tool` (`references/tool/`, MIT)
- **CATEGORY**: markdown; python; source-layout
- **Desc**: A tool
- **R1-relevance**: medium
- **License + RT**: MIT + RT1
- **Key paths**:
  - `README.md` — inspect for reusable shape
  - `src` — inspect for reusable shape
";
    assert!(add(r#"{"code_adapted": true}"#).ok().contains(block));
    let index = dir.path().join("references/INDEX.md");
    let text = std::fs::read_to_string(&index).unwrap();
    assert!(
        text.starts_with("# references/INDEX.md") && text.contains(block),
        "{text}"
    );

    let said = refs(dir.path(), &["refresh-relevance", "--ticket", "T-012"]).ok();
    assert!(said.contains("1 blocks updated"), "{said}");
    let text = std::fs::read_to_string(&index).unwrap();
    assert!(
        text.contains("- **T-012-relevance**: none\n- **Key paths**"),
        "{text}"
    );
    let said = refs(dir.path(), &["refresh-relevance", "--ticket", "T-012"]).ok();
    assert!(said.contains("0 blocks updated"), "{said}");

    let row = refs(
        dir.path(),
        &[&["triplet"], &of(r#"{"pattern_only": true}"#)[..]].concat(),
    )
    .ok();
    assert!(
        row.contains(
            "| 1 | `me/tool` + `README.md` | A tool | markdown; python; source-layout | MIT + RT0 |"
        ),
        "{row}"
    );
    add("{}").fails("me/tool");
    add("[]").fails("JSON object");

    std::fs::write(repo.join("LICENSE"), "GNU AFFERO GENERAL PUBLIC LICENSE\n").unwrap();
    let said = add(r#"{"code_adapted": true}"#).ok();
    assert!(
        said.contains("AGPL + RT0"),
        "copyleft code may only be studied: {said}"
    );
}

/// A client set up for 2.x starts the server with the old name.
#[test]
fn the_old_name_of_the_server_still_starts_it() {
    let b = Bench::new();
    let mut c = b.command(None);
    let out = c
        .arg("mcp-serve")
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stderr);
    assert!(!text.contains("unrecognized"), "{text}");
    assert!(!text.contains("2.x"), "{text}");
}
