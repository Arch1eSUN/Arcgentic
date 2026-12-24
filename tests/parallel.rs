#[allow(dead_code)]
mod bench;

use bench::Bench;

#[test]
fn three_tickets_collect_together_and_merge_by_reservation() {
    let b = Bench::new();
    let tickets = [("T-1", 12), ("T-2", 10), ("T-3", 11)];
    let mut config = String::new();
    for (id, _) in tickets {
        config.push_str(&format!(
            "[gates.{id}]\nrun = 'echo start {id} >> \"$GATE_LOG\"; sleep 1; echo end {id} >> \"$GATE_LOG\"'\n"
        ));
        if id != "T-3" {
            config.push_str("lock = 'machine'\n");
        }
    }
    b.write("arcgentic.toml", &config);
    b.commit("parallel gates");
    let base = b.git(&["rev-parse", "main"]);
    for (id, number) in tickets {
        b.ticket(
            id,
            &format!(
                "to: codex\nmodel: m\neffort: low\nbase: main\npaths: [{id}.txt]\n\
                 gates: [{id}]\nreserves: {{ migration: {number} }}"
            ),
        );
        b.worker(&format!("echo change > {id}.txt"));
        b.run(&["dispatch", id]).ok();
    }

    std::thread::scope(|scope| {
        let collectors = tickets.map(|(id, _)| {
            let bench = &b;
            scope.spawn(move || bench.run(&["collect", id]).ok())
        });
        for ((id, _), collector) in tickets.into_iter().zip(collectors) {
            let report = collector.join().unwrap();
            assert!(report.contains(&format!("gate {id}: exit 0 ")), "{report}");
        }
    });

    let log = || std::fs::read_to_string(b.home.join("gate.log")).unwrap();
    let collected = log();
    assert_eq!(collected.lines().count(), 6, "{collected}");
    let [first, second, free] = tickets.map(|(id, _)| {
        let start = collected.find(&format!("start {id}")).unwrap();
        let end = collected.find(&format!("end {id}")).unwrap();
        assert!(start < end, "{collected}");
        start..end
    });
    let overlaps =
        |x: &std::ops::Range<usize>, y: &std::ops::Range<usize>| x.start < y.end && y.start < x.end;
    assert!(!overlaps(&first, &second), "{collected}");
    assert!(
        overlaps(&free, &first) || overlaps(&free, &second),
        "{collected}"
    );

    for (id, _) in tickets {
        b.run(&["accept", id]).ok();
    }
    let plan = b.run(&["merge-plan"]).ok();
    let order: Vec<_> = plan
        .lines()
        .skip(1)
        .map(|line| line.split_whitespace().nth(1).unwrap())
        .collect();
    assert_eq!(order, ["T-2", "T-3", "T-1"], "{plan}");
    let mut expected = collected;
    for (i, id) in order.into_iter().enumerate() {
        b.run(&["merge", id]).ok();
        if i > 0 {
            expected.push_str(&format!("start {id}\nend {id}\n"));
        }
        assert_eq!(log(), expected);
        let status = b.run(&["status", id]).ok();
        assert!(
            status
                .lines()
                .any(|line| line == format!("gates: {id} exit 0")),
            "{status}"
        );
    }
    assert_eq!(
        b.git(&["log", "--reverse", "--format=%s", &format!("{base}..main")]),
        "Change T-2\nChange T-3\nChange T-1"
    );
}

#[test]
fn dispatch_at_max_running_leaves_nothing_behind() {
    let b = Bench::new();
    b.write(
        "arcgentic.toml",
        "max_running = 2\n[gates.test]\nrun = 'true'\n",
    );
    b.commit("limit running tickets");
    for id in ["T-1", "T-2", "T-3"] {
        b.codex_ticket(id, &format!("{id}.txt"));
    }
    // Without worker.sh the fake app starts each turn but never finishes it.
    for id in ["T-1", "T-2"] {
        b.run(&["dispatch", id]).ok();
    }
    let snapshot = || {
        (
            b.git(&["worktree", "list", "--porcelain"]),
            b.git(&["branch", "--list"]),
            b.read_state(),
            b.run(&["status"]).ok(),
        )
    };
    let before = snapshot();
    b.run(&["dispatch", "T-3"])
        .fails("2 tickets are already running (max_running");
    assert_eq!(snapshot(), before);
}
