//! Sessions named by the user's own template, and models the lead can choose.

#[allow(dead_code)]
mod bench;

use std::process::Command;

use bench::{Bench, Said, now_ms};
use serde_json::{Value, json};

const TEMPLATE: &str = "[sessions]\nname = \"{date}{n}｜{type}｜{id} {title}\"\n\
                        timezone = \"Asia/Shanghai\"\n";
const WORKER: (&str, &str) = ("CLAUDE_CODE_SESSION_ID", "worker");
const DAY: i64 = 24 * 3600;

/// Today as MMDD where the template counts its days.
fn today() -> String {
    let out = Command::new("/bin/date")
        .arg("+%m%d")
        .env("TZ", "Asia/Shanghai")
        .output()
        .unwrap();
    String::from_utf8(out.stdout).unwrap().trim().into()
}

fn codex(front: &str) -> String {
    format!(
        "to: codex\nmodel: m\neffort: low\nbase: main\npaths: [\"src/**\"]\ngates: [test]\n{front}"
    )
}

fn claude(front: &str) -> String {
    format!("to: claude\nbase: main\npaths: [\"src/**\"]\ngates: [test]\n{front}")
}

fn ticket_file(b: &Bench) -> String {
    std::fs::read_to_string(b.repo.join("docs/tickets/T-1.md")).unwrap()
}

/// The session the ticket is in, next to those that were there before and those it was
/// copied from.
fn opened(b: &Bench) -> Value {
    let state = b.read_state();
    let threads = state["threads"].as_object().unwrap();
    let copied = |id: &String| threads.values().any(|t| t["copyOf"] == id.as_str());
    let mut now = threads
        .iter()
        .filter(|(id, _)| !id.starts_with("old") && !copied(id));
    let found = now.next().unwrap().1.clone();
    assert!(now.next().is_none(), "{state}");
    found
}

#[test]
fn a_codex_session_gets_the_next_number_of_its_project_and_day() {
    let b = Bench::new();
    b.personal(TEMPLATE);
    let (today, now) = (today(), now_ms() / 1000);
    let thread = |name: &str, project: &str, made: i64, archived: bool| {
        json!({"name": name, "projectId": project, "createdAt": made, "archived": archived,
               "queue": []})
    };
    let mut state = b.read_state();
    state["threads"] = json!({
        "old-1": thread("no number yet", "p1", now, false),
        "old-2": thread(&format!("{today}4｜DOC｜Read me"), "p1", now, true),
        "old-3": thread(&format!("{today}7｜DOC｜Elsewhere"), "p2", now, false),
        "old-4": thread(&format!("{today}8｜DOC｜Last year"), "p1", now - 365 * DAY, false),
    });
    b.state(state);
    b.ticket("T-1", &codex("type: FEA"));
    b.worker("echo x > src/b.txt");
    b.run(&["dispatch", "T-1"]).ok();
    let name = format!("{today}5｜FEA｜T-1 Change T-1");
    assert_eq!(opened(&b)["name"], name.as_str());
    for args in [&["status"][..], &["status", "T-1"]] {
        let said = b.run(args).ok();
        assert!(said.contains(&name) && said.contains("m low"), "{said}");
    }

    // The second one of the project follows it.
    b.run(&["cancel", "T-1"]).ok();
    b.ticket("T-2", &codex("type: FIX"));
    b.run(&["dispatch", "T-2"]).ok();
    let state = b.read_state().to_string();
    assert!(state.contains(&format!("{today}6｜FIX｜T-2")), "{state}");
}

#[test]
fn a_ticket_must_have_the_type_its_session_name_needs() {
    let b = Bench::new();
    b.ticket("T-1", &codex("type: FEATURE"));
    b.run(&["ticket", "check", "T-1"]).fails("FEA, DES, FIX");
    b.ticket("T-1", &codex(""));
    b.run(&["ticket", "check", "T-1"]).ok();
    b.personal(TEMPLATE);
    b.run(&["ticket", "check", "T-1"])
        .fails("`type` is required");
    b.run(&["dispatch", "T-1"]).fails("`type` is required");
    b.nothing_was_left_behind();
    let draft = b.run(&["ticket", "new", "More", "--to", "claude"]).ok();
    let draft = std::fs::read_to_string(draft.trim()).unwrap();
    assert!(draft.contains("\ntype:\n"), "{draft}");
}

#[test]
fn a_review_has_the_type_of_what_it_reviews() {
    let b = Bench::new();
    b.personal(TEMPLATE);
    b.ticket("T-1", &claude("type: OPT"));
    b.run(&["dispatch", "T-1"]).ok();
    b.claude_session("worker", json!({}));
    b.claude_answers("T-1", "claude-small", "echo x > src/b.txt");
    b.run(&["collect", "T-1"]).ok();
    b.ticket(
        "R-1",
        "kind: review\nto: codex\nmodel: m\neffort: low\nreview_of: T-1",
    );
    b.worker("true");
    b.run(&["dispatch", "R-1"]).ok();
    let name = format!("{}0｜OPT｜R-1 Change R-1", today());
    assert_eq!(opened(&b)["name"], name.as_str());
}

#[test]
fn a_mistake_in_the_users_own_settings_is_named() {
    let b = Bench::new();
    for (text, why) in [
        ("[session]\n", "session"),
        ("[sessions]\nname = \"{day} {title}\"", "{day}"),
        ("[sessions]\nname = \"{title\"", "{title"),
        ("[sessions]\ntimezone = \"Asia/Shangai\"", "Asia/Shangai"),
    ] {
        b.personal(text);
        let said = b.run(&["status"]).fails(why);
        assert!(said.contains("data/config.toml"), "{said}");
    }
}

#[test]
fn a_ticket_still_goes_out_when_the_app_cannot_list_its_sessions() {
    let b = Bench::new();
    b.personal(TEMPLATE);
    b.flag("no-list");
    b.ticket("T-1", &codex("type: FEA"));
    b.worker("true");
    let said = b.run(&["dispatch", "T-1"]).ok();
    assert!(said.contains("thread/list is gone"), "{said}");
    assert_eq!(opened(&b)["name"], "T-1 Change T-1");
}

#[test]
fn a_new_claude_session_is_told_its_name_and_model() {
    let b = Bench::new();
    b.personal(TEMPLATE);
    b.ticket("T-1", &claude("type: FIX\nmodel: claude-big\neffort: high"));
    let said = b.run(&["dispatch", "T-1"]).ok();
    assert!(
        said.contains("claude-big") && said.contains("high"),
        "{said}"
    );
    let link = b.links();
    assert!(link.contains("begin%20T-1"), "{link}");
    assert!(!link.contains("not%20rename"), "{link}");

    let before = |minutes: i64| now_ms() - minutes * 60_000;
    let elsewhere = b.home.to_str().unwrap();
    // Close to midnight these can fall on the day before, which the count must leave out.
    let made = now_ms();
    b.claude_session("a", json!({"createdAt": made, "isArchived": true}));
    b.claude_session(
        "b",
        json!({"createdAt": made, "scheduledTaskId": "nightly"}),
    );
    b.claude_session("c", json!({"createdAt": made, "originCwd": elsewhere}));
    b.claude_session("d", json!({"createdAt": before(3 * 24 * 60)}));
    b.claude_session("later", json!({"createdAt": made + 60_000}));
    b.claude_session("worker", json!({"createdAt": made + 1}));
    b.run(&["begin", "T-1"])
        .fails("inside a Claude Code session");
    let said = b.run_as(WORKER, &["begin", "T-1"]).ok();
    let name = format!("{}1｜FIX｜T-1 Change T-1", today());
    for want in [
        name.as_str(),
        "set_session_title",
        "set_session_model",
        "claude-big",
        "set_session_effort",
        "high",
    ] {
        assert!(said.contains(want), "{want}: {said}");
    }

    // The user had picked the model before pressing send, and the name is set.
    b.claude_session(
        "worker",
        json!({"createdAt": made + 1, "title": name, "model": "claude-big", "effort": "high"}),
    );
    let said = b.run_as(WORKER, &["begin", "T-1"]).ok();
    assert!(!said.contains("set_session"), "{said}");
    b.claude_answers("T-1", "claude-big", "echo x > src/b.txt");
    let said = b.run(&["status", "T-1"]).ok();
    assert!(
        said.contains(&name) && said.contains("claude-big high"),
        "{said}"
    );
    let said = b.run(&["collect", "T-1"]).ok();
    assert!(said.contains("Answered by claude-big high."), "{said}");
    assert!(!said.contains("WARNING"), "{said}");
}

#[test]
fn the_lead_hears_when_another_model_answered() {
    let b = Bench::new();
    b.ticket("T-1", &claude("model: claude-big\neffort: high"));
    b.run(&["dispatch", "T-1"]).ok();
    b.claude_session("worker", json!({}));
    let said = b.run_as(WORKER, &["begin", "T-1"]).ok();
    assert!(!said.contains("set_session_title"), "no template: {said}");
    b.claude_answers("T-1", "claude-small-20261001", "echo x > src/b.txt");
    let said = b.run(&["collect", "T-1"]).ok();
    assert!(
        said.contains("WARNING: the ticket asks for claude-big high"),
        "{said}"
    );
}

#[test]
fn a_claude_session_that_was_open_keeps_its_name_but_not_its_model() {
    let b = Bench::new();
    b.personal(TEMPLATE);
    b.claude_session(
        "worker",
        json!({"createdAt": now_ms() - 1000, "title": "Mine"}),
    );
    let waiting = b
        .command(Some(WORKER))
        .arg("next")
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(500));
    b.ticket("T-1", &claude("type: FIX\nmodel: claude-big"));
    b.run(&["dispatch", "T-1"]).ok();
    let got = Said::from(waiting.wait_with_output().unwrap()).ok();
    assert!(got.contains("begin T-1"), "{got}");
    let said = b.run_as(WORKER, &["begin", "T-1"]).ok();
    assert!(!said.contains("set_session_title"), "{said}");
    assert!(said.contains("claude-big"), "{said}");
    assert!(!said.contains("set_session_effort"), "none asked: {said}");
    let other = ("CLAUDE_CODE_SESSION_ID", "other");
    b.run_as(other, &["begin", "T-1"]).fails("another session");
}

#[test]
fn without_a_template_or_model_a_claude_session_is_left_as_it_is() {
    let b = Bench::new();
    b.ticket("T-1", &claude(""));
    b.run(&["dispatch", "T-1"]).ok();
    let link = b.links();
    assert!(
        link.contains("not%20rename") && !link.contains("begin"),
        "{link}"
    );
}

#[test]
fn a_model_chosen_at_dispatch_is_written_into_the_ticket() {
    let b = Bench::new();
    b.codex_ticket("T-1", "src/**");
    b.worker("echo x > src/b.txt");
    let before = ticket_file(&b);
    b.run(&["dispatch", "T-1", "--model", "nope"])
        .fails("it offers m, strong");
    b.run(&["dispatch", "T-1", "--effort", "extreme"])
        .fails("no effort `extreme`");
    assert_eq!(ticket_file(&b), before, "refused, so nothing changed");
    b.nothing_was_left_behind();

    b.run(&["dispatch", "T-1", "--model", "strong", "--effort", "medium"])
        .ok();
    let t = opened(&b);
    assert_eq!(
        (&t["model"], &t["effort"]),
        (&json!("strong"), &json!("medium"))
    );
    let now = ticket_file(&b);
    assert!(
        now.contains("model: \"strong\"\neffort: \"medium\"\n"),
        "{now}"
    );
    assert_eq!(now.lines().count(), before.lines().count());
    b.run(&["revise", "T-1"]).fails("has not changed");
}

#[test]
fn a_ticket_that_is_out_can_go_on_with_another_model() {
    let b = Bench::new();
    b.codex_ticket("T-1", "src/**");
    b.worker("echo x >> src/b.txt");
    b.run(&["dispatch", "T-1"]).ok();
    b.run(&["collect", "T-1"]).ok();
    b.run(&["reject", "T-1", "--text", "more", "--model", "nope"])
        .fails("it offers m, strong");
    let before = ticket_file(&b);
    let strong = ["reject", "T-1", "--text", "more", "--model", "strong"];
    b.flag("no-fork");
    b.run(&strong).fails("cannot fork");
    std::fs::remove_file(b.home.join("codex/no-fork")).unwrap();
    assert_eq!(ticket_file(&b), before, "refused, so nothing changed");
    let said = b.run(&["status", "T-1"]).ok();
    assert!(said.contains("0 rejected"), "{said}");

    b.archive();
    let said = b.run(&strong).ok();
    assert!(said.contains("in a copy of its session"), "{said}");
    let copy = opened(&b);
    assert_eq!(
        (&copy["model"], &copy["permissions"], &copy["name"]),
        (
            &json!("strong"),
            &json!(":workspace"),
            &json!("T-1 Change T-1")
        )
    );
    assert!(ticket_file(&b).contains("model: \"strong\""));
    b.run(&["revise", "T-1"]).fails("has not changed");
    let said = b.run(&["collect", "T-1"]).ok();
    assert!(said.contains("Answered by strong low."), "{said}");

    // The same change made in the file; then the user says something and stops the session.
    let changed = ticket_file(&b).replace("effort: low", "effort: medium");
    b.write("docs/tickets/T-1.md", &changed);
    b.worker("exit 9");
    std::fs::write(b.home.join("codex/user-says"), "use tabs").unwrap();
    b.run(&["revise", "T-1"]).ok();
    assert_eq!(opened(&b)["effort"], "medium");
    b.worker("echo x >> src/b.txt");
    b.run(&["send", "T-1", "--text", "go on", "--model", "m"])
        .ok();
    assert_eq!(opened(&b)["model"], "m");
    let said = b.run(&["collect", "T-1"]).ok();
    assert_eq!(said.matches("use tabs").count(), 1, "{said}");
}

#[test]
fn a_session_that_is_working_keeps_its_model() {
    let b = Bench::new();
    b.codex_ticket("T-1", "src/**");
    b.run(&["dispatch", "T-1"]).ok();
    let changed = ticket_file(&b).replace("model: m", "model: strong");
    b.write("docs/tickets/T-1.md", &changed);
    b.run(&["revise", "T-1"]).fails("still working");
    assert_eq!(opened(&b)["model"], "m");
    let said = b.run(&["status", "T-1"]).ok();
    assert!(said.contains("model: m low"), "{said}");
}

#[test]
fn a_claude_ticket_can_go_on_with_another_model() {
    let b = Bench::new();
    b.ticket("T-1", &claude(""));
    b.run(&["dispatch", "T-1", "--effort", "extreme"])
        .fails("low, medium, high, xhigh, max");
    b.run(&["dispatch", "T-1"]).ok();
    b.claude_session("worker", json!({}));
    b.claude_answers("T-1", "claude-small", "echo x > src/b.txt");
    b.run(&["collect", "T-1"]).ok();
    b.run(&["reject", "T-1", "--text", "more", "--model", "claude-big"])
        .ok();
    let links = b.links();
    let last = links.lines().last().unwrap();
    assert!(last.contains("begin%20T-1"), "{last}");
    assert!(ticket_file(&b).contains("model: \"claude-big\""));
}

#[test]
fn a_chat_for_the_user_to_send_leaves_the_name_to_their_own_rule() {
    let b = Bench::new();
    b.codex_ticket("T-1", "src/**");
    let said = b.run(&["dispatch", "T-1", "--by-hand"]).ok();
    assert!(said.contains("m low"), "{said}");
    assert!(b.links().contains("not%20rename"));
    b.personal("[sessions]\nname = \"{id} {title}\"");
    b.run(&["cancel", "T-1"]).ok();
    b.run(&["clean", "T-1"]).ok();
    b.run(&["dispatch", "T-1", "--by-hand"]).ok();
    let links = b.links();
    assert!(!links.lines().last().unwrap().contains("not%20rename"));
}

#[test]
fn the_models_of_both_apps_are_listed() {
    let b = Bench::new();
    b.claude_session("x", json!({"model": "claude-old", "lastActivityAt": 5}));
    b.claude_session("y", json!({"model": "claude-big", "lastActivityAt": 9}));
    b.claude_session("z", json!({"model": "claude-old", "lastActivityAt": 3}));
    let said = b.run(&["models"]).ok();
    assert!(
        said.contains("strong") && said.contains("low, medium"),
        "{said}"
    );
    assert_eq!(said.matches("claude-old").count(), 1, "{said}");
    assert!(
        said.find("claude-big") < said.find("claude-old"),
        "newest first: {said}"
    );
}
