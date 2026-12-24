---
id: T-008
title: Check the lead's reference against the code
kind: review
to: codex
model: gpt-6.3-astra
effort: medium
review_of: T-004
---

## Background

T-004 describes every command and tool for the session that leads. Fixes made while it was being
written changed some of that behaviour, so parts of the page may no longer be true. A lead that
follows a wrong line loses work or waits for something that never comes.

## Read first

- The diff below, which adds `docs/reference/leading.md`.
- The code in this folder, which is newer than the diff: `src/main.rs`, `src/mcp.rs`, `src/flow.rs`,
  `src/ticket.rs`, `src/doctor.rs`, and `docs/reference/tickets.md`.

## Do

Compare each statement of the page with the code as it is in this folder now:

1. Exit codes, printed lines and the refusals listed per command and tool.
2. What `collect`, `reject`, `send`, `revise`, `cancel`, `merge` and `clean` do to a ticket's state.
3. What needs the user, and what the page says to do when something goes wrong.
4. Refusals or steps in the code that a lead will meet and the page does not mention.

## Do not

- Change nothing. Reading is enough: no build, no tests.
- No comments on style, naming, wording or length.

## Acceptance

- Each finding quotes the sentence, names file and line of the code that contradicts it, and gives
  the correct statement.
- Sorted by severity: must fix, should fix, note. If a level is empty, say so.
