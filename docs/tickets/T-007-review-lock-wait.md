---
id: T-007
title: Review the lock wait and its schema change
kind: review
to: claude
review_of: T-005
---

## Background

T-005 changes the database that every arcgentic process on this Mac shares, including the lead's and
the notifiers'. A mistake there loses or misreads the state of tickets that are already out.

## Read first

- The ticket, the gate results and the diff below.
- `src/store.rs`: `migrate`, `MIGRATIONS`, `gate_ran`, `gates_on`.
- `src/gate.rs`, `src/lock.rs`, and `run_gates` and `delivery_report` in `src/flow.rs`.

## Do

Look for what is wrong, not for what could be nicer:

1. Can the schema step lose a row, run twice, or leave a half-migrated file when two processes open
   it at once or one is killed?
2. Is step 1 untouched, and does a database written by it read back correctly?
3. Is the wait measured around the lock alone? Is `ms` still only the gate's own time?
4. Is every place that creates or reads a `GateRun` updated? Is the line without a wait unchanged?
5. Do the tests fail when the behaviour they name is broken?

## Do not

- Change nothing, and do not run anything that writes outside a temporary folder.
- No comments on style, naming or wording.

## Acceptance

- Each finding names file and line, what goes wrong with which input, and how you know.
- Sorted by severity: must fix, should fix, note. If a level is empty, say so.
