//! The whole life of a ticket against a stand-in for the Codex app.

#[allow(dead_code)]
mod bench;

use std::io::{BufRead, Write};
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use bench::{Bench, Said};
use serde_json::{Value, json};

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
    assert!(said.contains("gate test: exit 0 in "), "{said}");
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
    let said = b.run(&["gate", "test"]).ok();
    assert!(said.contains("gate test: exit 0 ("), "{said}");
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
fn an_archived_session_comes_back_when_its_ticket_goes_on() {
    let b = Bench::new();
    b.codex_ticket("T-1", "src/**");
    b.worker("echo x >> src/b.txt");
    b.run(&["dispatch", "T-1"]).ok();
    b.archive();
    b.run(&["collect", "T-1"]).ok();
    b.run(&["reject", "T-1", "--text", "one more line"]).ok();
    b.run(&["collect", "T-1"]).ok();
    assert!(b.delivered().0.contains("one more line"));

    // Also when a message is still waiting in it.
    b.worker("exit 9");
    b.run(&["reject", "T-1", "--text", "stop here"]).ok();
    b.run_held(&["send", "T-1", "--text", "held back"]).ok();
    assert_eq!(b.delivered().1, 1);
    b.archive();
    let said = b.run(&["cancel", "T-1"]).ok();
    assert!(said.contains("taken back"), "{said}");
    assert_eq!(b.delivered().1, 0);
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
    b.run(&["collect", "T-1"]).ok();
    b.run(&["cancel", "T-1"]).ok();
    b.run(&["clean", "T-1"]).fails("never merged");
    let trees = b.git(&["worktree", "list"]);
    assert_eq!(trees.lines().count(), 2, "a refusal removes nothing");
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
fn a_session_never_works_out_of_sight() {
    let b = Bench::new();
    b.codex_ticket("T-1", "src/**");
    b.worker("echo x > src/b.txt");
    b.run(&["dispatch", "T-1"]).ok();
    let wake = format!("codex://threads/wake/{}\n", b.thread());
    assert_eq!(b.links(), wake, "an open window is left as it is");
    b.run(&["collect", "T-1"]).ok();
    b.flag("no-window");
    b.run(&["reject", "T-1", "--text", "again"]).ok();
    let shown = format!("codex://threads/{}\n", b.thread());
    assert_eq!(b.links(), format!("{wake}{wake}{shown}"));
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
    let record = folder.join("0b7e2f8c-0000-4000-8000-000000000001.jsonl");
    let told = json!({"type": "user", "message": {"content": format!("do (ref {reference})")}});
    std::fs::write(&record, told.to_string()).unwrap();
    // A second session would work in the same folder as this one.
    let ticket = std::fs::read_to_string(b.repo.join("docs/tickets/T-1.md")).unwrap();
    b.write("docs/tickets/T-1.md", &format!("{ticket}more\n"));
    b.run(&["revise", "T-1"]).fails("still working");
    b.write("docs/tickets/T-1.md", &ticket);
    let records = [
        told,
        json!({"type": "assistant", "timestamp": "2026-12-24T00:00:00.000Z", "message": {
            "model": "claude-x", "stop_reason": "end_turn",
            "content": [{"type": "text", "text": "MY STORY\nRESULT ticket=T-1 status=done"}]}}),
    ];
    std::fs::write(record, records.map(|r| r.to_string()).join("\n")).unwrap();
    assert!(b.run(&["collect", "T-1"]).ok().contains("claude-x"));

    b.ticket(
        "R-1",
        "kind: review\nto: codex\nmodel: m\neffort: low\nreview_of: T-1",
    );
    b.worker("cat \"$(printf '%s' \"$MESSAGE\" | sed -n 's/.*what it says: //p')\"");
    b.run(&["dispatch", "R-1"]).ok();
    let state = b.read_state();
    assert_eq!(state["threads"][b.thread()]["permissions"], ":read-only");
    b.run(&["accept", "R-1"]).fails("not delivered");
    let said = b.run(&["collect", "R-1"]).ok();
    assert!(
        said.contains("+NEW LINE") && said.contains("- test: exit 0"),
        "{said}"
    );
    assert!(!said.contains("MY STORY"), "{said}");
    assert!(b.run(&["collect", "R-1"]).ok().contains("accept R-1"));

    // Accepting is how a review ends; its session is then free to lead.
    let reviewer = b.thread();
    let reviewer = ("CODEX_THREAD_ID", reviewer.as_str());
    b.run_as(reviewer, &["merge", "R-1"]).fails("only the lead");
    let said = b.run(&["accept", "R-1"]).ok();
    assert!(said.contains("R-1-round1.md"), "{said}");
    b.run_as(reviewer, &["merge", "R-1"]).fails("is a review");
    let said = b.run(&["status"]).ok();
    assert!(said.contains("R-1      accepted "), "{said}");
    b.run(&["cancel", "R-1"]).fails("already accepted");
    assert!(!b.run(&["merge-plan"]).ok().contains("R-1"));
    b.run(&["clean", "R-1"]).ok();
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
    b.lead(lead);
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

#[test]
fn the_user_is_told_when_the_lead_stops_but_not_while_it_waits_for_other_work() {
    let b = Bench::new();
    let lead = ("CODEX_THREAD_ID", "lead");
    b.codex_ticket("T-1", "src/one/**");
    b.codex_ticket("T-2", "src/two/**");
    b.lead("lead");
    // Without a worker T-2 keeps running.
    b.run_as(lead, &["dispatch", "T-2"]).ok();
    let threads = b.read_state()["threads"].clone();
    let second = threads.as_object().unwrap().keys().find(|k| *k != "lead");
    // The lead collects T-1 and leaves the notice about T-2 at that.
    let program = env!("CARGO_BIN_EXE_arcgentic");
    b.worker(&format!(
        "case \"$MESSAGE\" in
        arcgentic:*T-1*) CODEX_THREAD_ID=lead '{program}' collect T-1;;
        arcgentic:*) ;;
        *) mkdir -p src/one && echo x > src/one/x;; esac"
    ));
    b.run_as(lead, &["dispatch", "T-1"]).ok();
    b.eventually("the lead collects T-1", || {
        b.run(&["status"]).ok().contains("delivered")
    });
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(b.notes(), "", "T-2 is still out");

    b.record(
        second.unwrap(),
        json!({"type": "task_complete", "last_agent_message": "RESULT ticket=T-2 status=done"}),
    );
    b.eventually("the user is told", || !b.notes().is_empty());
    std::thread::sleep(Duration::from_secs(2));
    let notes = b.notes();
    assert_eq!(notes.lines().count(), 1, "{notes}");
    assert!(notes.contains("T-1 (delivered)"), "{notes}");
    assert!(notes.contains("T-2 (finished, not collected)"), "{notes}");
    assert!(b.run(&["status", "T-2"]).ok().contains("told the user"));
}

#[test]
fn a_ticket_the_lead_leaves_is_reported_although_others_are_running() {
    let b = Bench::new();
    let lead = ("CODEX_THREAD_ID", "lead");
    b.codex_ticket("T-1", "src/one/**");
    b.codex_ticket("T-2", "src/two/**");
    b.lead("lead");
    b.run_as(lead, &["dispatch", "T-2"]).ok();
    b.worker("true");
    b.run_as(lead, &["dispatch", "T-1"]).ok();
    b.eventually("the user is told", || {
        b.notes().contains("T-1 (finished, not collected)")
    });
}

#[test]
fn two_tickets_that_finish_together_make_one_notification() {
    let b = Bench::new();
    b.codex_ticket("T-1", "src/one/**");
    b.codex_ticket("T-2", "src/two/**");
    b.worker("true");
    b.lead("lead");
    for id in ["T-1", "T-2"] {
        let mut dispatch = b.command(Some(("CODEX_THREAD_ID", "lead")));
        // Long enough for the second notice to go out while the first is being watched.
        dispatch.env("ARCGENTIC_LEAD_PAUSE", "4");
        assert!(dispatch.args(["dispatch", id]).status().unwrap().success());
    }
    b.eventually("the user is told", || !b.notes().is_empty());
    std::thread::sleep(Duration::from_secs(3));
    let notes = b.notes();
    assert_eq!(notes.lines().count(), 1, "{notes}");
    assert!(notes.contains("T-1") && notes.contains("T-2"), "{notes}");
}

#[test]
fn the_user_is_told_when_the_lead_no_longer_exists() {
    let b = Bench::new();
    b.codex_ticket("T-1", "src/**");
    b.worker("true");
    b.run_as(("CODEX_THREAD_ID", "gone"), &["dispatch", "T-1"])
        .ok();
    b.eventually("the user is told", || {
        b.notes().contains("could not be told about T-1")
    });
}

#[test]
fn the_user_is_told_when_a_stopped_lead_cannot_get_its_notice() {
    let b = Bench::new();
    b.codex_ticket("T-1", "src/**");
    b.worker("true");
    b.lead("lead");
    let mut state = b.read_state();
    state["threads"]["lead"]["paused"] = json!(true);
    b.state(state);
    b.record("lead", json!({"type": "turn_aborted"}));
    b.run_as(("CODEX_THREAD_ID", "lead"), &["dispatch", "T-1"])
        .ok();
    b.eventually("the user is told", || b.notes().contains("T-1"));
}

#[test]
fn a_lead_that_finished_everything_leaves_the_user_alone() {
    let b = Bench::new();
    b.codex_ticket("T-1", "src/**");
    // The lead's own turn, started by the notice, drops the ticket.
    let program = env!("CARGO_BIN_EXE_arcgentic");
    b.worker(&format!(
        "case \"$MESSAGE\" in arcgentic:*) CODEX_THREAD_ID=lead '{program}' cancel T-1;; esac"
    ));
    b.lead("lead");
    b.run_as(("CODEX_THREAD_ID", "lead"), &["dispatch", "T-1"])
        .ok();
    b.eventually("the lead cancels", || {
        b.run(&["status"]).ok().contains("cancelled")
    });
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(b.notes(), "");
}

#[test]
fn a_project_registered_through_a_link_is_pointed_out() {
    let b = Bench::new();
    assert!(!b.run(&["doctor"]).text.contains("is a link"));
    let link = b.home.join("shortcut");
    std::os::unix::fs::symlink(&b.repo, &link).unwrap();
    b.state(json!({"threads": {}, "projects": [
        {"id": "p1", "name": "app", "roots": [{"path": link}]}]}));
    let said = b.run(&["doctor"]).text;
    assert!(said.contains("\nnote Codex project: \"app\""), "{said}");
    assert!(said.contains("is a link"), "{said}");
}

#[test]
fn nothing_keeps_waiting_for_a_project_that_was_deleted() {
    let b = Bench::new();
    b.codex_ticket("T-1", "src/**");
    b.run_as(("CODEX_THREAD_ID", "lead"), &["dispatch", "T-1"])
        .ok();
    let (told, _) = b.delivered();
    let reference = told.split("(ref ").nth(1).unwrap()[..32].to_string();
    let waiting = || {
        let found = std::process::Command::new("pgrep")
            .args(["-f", &format!("notify T-1 {reference}")])
            .status();
        found.unwrap().success()
    };
    assert!(waiting());
    std::fs::remove_dir_all(&b.repo).unwrap();
    b.eventually("the notifier ends", || !waiting());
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
    b.lead("lead");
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
        let mut empty = on.clone();
        empty["text"] = " ".into();
        let (failed, said) = m.call(Some("lead"), "reject", empty);
        assert!(failed && said.contains("text is empty"), "{said}");
        let (failed, said) = m.call(Some("lead"), tool, on.clone());
        assert!(!failed, "{tool}: {said}");
    }
    assert_eq!(b.git(&["show", "main:src/b.txt"]), "x");
}

#[test]
fn a_codex_lead_chooses_the_model_with_the_same_tools() {
    let b = Bench::new();
    b.codex_ticket("T-1", "src/**");
    b.worker("true");
    b.lead("lead");
    let mut m = Mcp::start(&b);
    let listed = m.ask("tools/list", json!({}));
    for name in ["dispatch", "reject", "send"] {
        let tools = listed["tools"].as_array().unwrap();
        let tool = tools.iter().find(|t| t["name"] == name).unwrap();
        for field in ["model", "effort"] {
            let about = &tool["inputSchema"]["properties"][field];
            assert!(about["description"].is_string(), "{name}: {tool}");
        }
    }
    let (_, said) = m.call(Some("lead"), "models", json!({"folder": b.repo}));
    assert!(said.contains("strong"), "{said}");
    let mut on = json!({"folder": b.repo, "ticket": "T-1", "model": "nope"});
    let (failed, said) = m.call(Some("lead"), "dispatch", on.clone());
    assert!(failed && said.contains("it offers m, strong"), "{said}");
    on["model"] = "strong".into();
    let (failed, said) = m.call(Some("lead"), "dispatch", on);
    assert!(!failed && said.contains("(strong low)"), "{said}");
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
