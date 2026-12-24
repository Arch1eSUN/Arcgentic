---
id: T-005
title: Tell the lead how long a gate waited for its lock
kind: build
to: codex
model: gpt-6.3-astra
effort: medium
base: v3
paths: ["src/gate.rs", "src/store.rs", "src/flow.rs", "src/main.rs"]
depends_on: [T-003]
gates: [lint, test]
reserves: { schema: 2 }
---

## Background

Gates that share a machine-wide lock queue up. The only sign of it is a line on stderr, which a Codex
lead never sees because it works through MCP tools. The reported time leaves the wait out, so a
`collect` that took ten minutes claims its gate took one, and the lead cannot tell why.

## Read first

- `src/gate.rs`: `run`; `src/lock.rs`: `acquire`.
- `src/store.rs`: `MIGRATIONS`, `migrate`, `GateRun`, `gate_ran`, `gates_on`.
- `src/flow.rs`: `run_gates`, `delivery_report`.
- `src/main.rs`: `run_gate`.

## Do

1. `gate::run` measures how long it waited for its lock. `GateRun` gets `waited_ms`, 0 when the gate
   has no lock or got it at once. `ms` stays the gate's own running time.
2. Store it: schema step 2 adds the column to `gate_runs`. Databases written by step 1 keep every
   row and read back as 0. Do not edit step 1.
3. `delivery_report` and `arcgentic gate` say it when there was a wait, for example
   `gate test: exit 0 in 41.2s, after waiting 12.0s for its lock (…)`. Without a wait the line stays
   exactly as it is today. Both use the same function for the line.
4. Unit tests: a gate whose lock is held for a moment reports a wait and an unchanged `ms`; a gate
   without a lock reports 0; the line with and without a wait; a database created with only step 1
   and one gate run opens, keeps that run, and accepts a new one.

## Do not

- No new command, option or dependency. Keep the message on stderr.
- Do not touch `tests/`: ticket T-006 is changing it right now.

## Acceptance

- `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` and `cargo test` pass.
  Cargo is at `~/.cargo/bin/cargo`; dependencies are already downloaded, so add `--offline`.
