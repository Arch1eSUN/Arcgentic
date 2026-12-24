---
id: T-003
title: Say in which order to merge
kind: build
to: codex
model: gpt-6.3-astra
effort: medium
base: v3
paths: ["src/order.rs", "src/flow.rs", "src/main.rs", "tests/merge_plan.rs"]
depends_on: [T-001]
gates: [lint, test]
reserves: {}
---

## Background

Several accepted tickets are merged one after another. Some migration tools refuse files that
arrive out of numerical order, so tickets that reserve numbers have to go in ascending order.
Dependencies need no sorting: a ticket cannot be dispatched before what it depends on is merged.

## Read first

- `src/ticket.rs`: `Spec.reserves`, `Block::range`.
- `src/store.rs`: `State`, `Row`.
- `src/flow.rs`: `overview`, `merge`, `gate_summary`; how `Flow` reads tickets.
- `src/main.rs`: how a command is declared.
- `tests/route.rs` and `tests/support/fake_codex.py`: how the whole route is tested.

## Do

1. `src/order.rs`: a pure function that takes the unmerged build tickets in dispatch order, each with
   whether it is accepted, and returns
   - the accepted tickets in merge order;
   - for each of them, the unmerged tickets that hold lower numbers of the same kind but are not
     accepted yet.
   A ticket goes before another when, for a kind both reserve, its range is lower. Tickets that share
   no kind keep their dispatch order.
2. When two kinds demand opposite orders, or several tickets form a cycle that way, return an error
   that names the tickets and the kinds. Do not guess.
3. `Flow::merge_plan` and a `merge-plan` command. It prints one numbered line per accepted ticket:
   id, title, its reserved numbers. Under a line, one warning per lower-numbered ticket that is not
   accepted: its id, its state, its numbers, and that merging now puts the numbers out of order.
   With no accepted ticket it says so.
4. Unit tests in `src/order.rs`: no reserves, one kind, two kinds that agree, two kinds that disagree,
   a three-ticket cycle, a lower ticket that is not accepted. Numbers compare as numbers: 9 before 10.
5. `tests/merge_plan.rs`: one test through the real program with two accepted tickets dispatched in
   the wrong numerical order and a third one with lower numbers that is still running. Reuse
   `tests/support/fake_codex.py`; copy only the few helper lines you need from `tests/route.rs`.

## Do not

- `merge` itself does not change; the lead decides.
- No new dependency, no graph library, no extra options.
- Do not change files outside `paths`.

## Acceptance

- `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` and `cargo test` pass.
  Cargo is at `~/.cargo/bin/cargo`; dependencies are already downloaded, so add `--offline`.
