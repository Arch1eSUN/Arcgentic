//! Reasons for sending work back that return in another ticket.

#[allow(dead_code)]
mod bench;

use bench::Bench;

/// Deliver `id` and send it back with this reason.
fn reject(b: &Bench, id: &str, why: &str) {
    b.codex_ticket(id, &format!("src/{id}/**"));
    // Different every time: the next round starts as soon as this one is rejected.
    b.worker(&format!("mkdir -p src/{id}; uuidgen > src/{id}/x"));
    b.run(&["dispatch", id]).ok();
    b.run(&["collect", id]).ok();
    b.run(&["reject", id, "--text", why]).ok();
}

#[test]
fn a_reason_that_returns_in_another_ticket_is_shown_with_its_tickets() {
    let b = Bench::new();
    let said = b.run(&["lesson"]).ok();
    assert!(said.contains("Nothing was rejected"), "{said}");

    reject(
        &b,
        "T-1",
        "Two things:\n\n1. The port is hard-coded in\n   src/server.rs.\n2. 错误信息没有翻译成中文。",
    );
    let said = b.run(&["lesson"]).ok();
    assert!(said.contains("No reason came back"), "{said}");

    reject(
        &b,
        "T-2",
        "Again the port is hard-coded, now in the client.",
    );
    reject(&b, "T-3", "- 这里的错误信息也没有翻译\n- Rename the test.");
    let said = b.run(&["lesson"]).ok();
    assert!(said.contains("2 reasons came back"), "{said}");
    // A wrapped point stays one point.
    assert!(
        said.contains("The port is hard-coded in src/server.rs."),
        "{said}"
    );
    let port = said.find("T-1, T-2").expect(&said);
    let language = said.find("T-1, T-3").expect(&said);
    assert_ne!(port, language);
    assert!(!said.contains("Rename the test"), "{said}");
}

#[test]
fn the_same_ticket_twice_is_not_a_pattern() {
    let b = Bench::new();
    reject(&b, "T-1", "The port is hard-coded.");
    b.run(&["collect", "T-1"]).ok();
    b.run(&["reject", "T-1", "--text", "The port is still hard-coded."])
        .ok();
    let said = b.run(&["lesson"]).ok();
    assert!(said.contains("No reason came back"), "{said}");
}
