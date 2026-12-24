---
id: T-004
title: Reference for the session that leads
kind: build
to: claude
base: v3
paths: ["docs/reference/leading.md"]
depends_on: [T-002, T-003]
gates: [lint]
reserves: {}
---

## Background

`docs/reference/tickets.md` explains the files a lead writes. Nothing explains how to lead: which
command follows which, how results come back, and what differs between a Claude and a Codex lead.

## Read first

- `src/main.rs`: the commands, their help texts and exit codes.
- `src/mcp.rs`: the same commands as tools for a Codex lead, and `install`.
- `src/flow.rs`: what each command requires and what it tells the lead next.
- `docs/reference/tickets.md`: link to it instead of repeating it.

## Do

Write `docs/reference/leading.md` in English, for a user who wants to try it and for the session
that leads:

1. Setup, once per project: `arcgentic.toml`, the Codex project, `mcp install` for a Codex lead,
   `doctor`.
2. One ticket from start to end as a Claude lead, with the exact commands and what each prints or
   returns, including the exit codes of `wait`.
3. The same as a Codex lead: the tools, and that the result arrives as a message so it must not poll.
4. A table: command, tool (or "command line only"), when to use it, what it refuses.
5. What needs the user: sending a new Claude session once, and pressing Resume after they stopped
   a Codex session.
6. When something goes wrong: blocked, stopped, wrong settings, failed gate, a merge conflict, two
   rejections. One line each on what the lead does.

## Do not

- Describe only what the code does now. If code and this ticket disagree, follow the code and say so
  in your last message.
- No marketing, no roadmap, no other documents, no change to code.

## Acceptance

- Every command in `src/main.rs` that is not hidden and every tool in `src/mcp.rs` is in the table.
- Every command shown can be copied and run.
