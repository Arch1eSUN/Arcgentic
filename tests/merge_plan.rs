#[allow(dead_code)]
mod bench;

use bench::Bench;

#[test]
fn accepted_tickets_warn_about_a_running_lower_reservation() {
    let b = Bench::new();
    let arc = |args: &[&str]| b.run(args).ok();
    assert_eq!(arc(&["merge-plan"]), "No accepted tickets.\n");
    for (id, number) in [("T-001", 10), ("T-002", 9), ("T-003", 8)] {
        b.ticket(
            id,
            &format!(
                "to: codex\nmodel: m\neffort: low\nbase: main\npaths: [{id}.txt]\n\
                 gates: [test]\nreserves: {{ migration: {number} }}"
            ),
        );
        if number == 8 {
            std::fs::remove_file(b.home.join("codex/worker.sh")).unwrap();
        } else {
            b.worker(&format!("echo change > {id}.txt"));
        }
        arc(&["dispatch", id]);
        if number != 8 {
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
