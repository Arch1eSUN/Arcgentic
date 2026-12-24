---
id: T-006
title: Test three tickets at once from dispatch to merge
kind: build
to: codex
model: gpt-6.3-astra
effort: medium
base: v3
paths: ["tests/route.rs", "tests/merge_plan.rs", "tests/parallel.rs", "tests/bench/**"]
depends_on: [T-003]
gates: [lint, test]
reserves: {}
---

## Background

Working in parallel rests on four rules: gates that share a lock take turns, reserved numbers decide
the merge order, a ticket whose base has moved runs its gates again, and no more than `max_running`
tickets run at once. Each rule is tested alone or not at all; nothing tests them together. The test
bench also lives inside `tests/route.rs`, so `tests/merge_plan.rs` carries a second copy of its setup.

## Read first

- `tests/route.rs`: `Bench`, `Said` and the tests about locks and a moved base.
- `tests/merge_plan.rs`, `tests/support/fake_codex.py`.
- `src/flow.rs`: `dispatch`, `merge`, `merge_plan`; `src/order.rs`: `plan`.

## Do

1. Move `Bench`, `Said` and what they need out of `tests/route.rs` into `tests/bench/mod.rs`, without
   changing what they do. `tests/route.rs` and `tests/merge_plan.rs` use it; the copied setup goes.
   Every existing test keeps its name and its assertions.
2. `tests/parallel.rs`, one test for the whole way. Three tickets are out at the same time and
   reserve numbers of one kind in another order than they were dispatched. The gates of two of them
   share a lock, the third gate has none. Collect all three at once, accept them, and merge them in
   the order `merge-plan` prints. Assert:
   - the two gates with the lock never overlap, and the third one does overlap one of them;
   - `merge-plan` lists them by number, not by dispatch;
   - the first merge runs no gate again; each later one runs the ticket's gate exactly once more;
   - the base ends up with the three commits in that order, and every gate exit code is 0.
3. `tests/parallel.rs`, a second test: with `max_running` tickets still working, one more dispatch is
   refused and leaves no worktree, branch, session or ticket record behind.

## Do not

- No change under `src/`: ticket T-005 is working there right now. If a test shows a bug in `src/`,
  stop and report it as blocked.
- No fixed sleeps to wait for something; `Bench::eventually` polls. A gate that has to take a moment
  may sleep.

## Acceptance

- `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` and `cargo test` pass.
  Cargo is at `~/.cargo/bin/cargo`; dependencies are already downloaded, so add `--offline`.
- `cargo test -- --list` still names every test it named before.
