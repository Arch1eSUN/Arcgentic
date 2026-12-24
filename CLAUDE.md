# Working on Arcgentic

Arcgentic is one Rust program and four skills. The session you plan in leads: it writes tickets, sends
each to a visible Codex or Claude session, reads what comes back and merges it. The program carries
tickets, commits, runs gates, holds locks and merges. It never judges.

This repository is public. Keep private project names, local paths and keys out of it.

## Where things are

| Path | What |
|---|---|
| `src/flow.rs` | Every step of a ticket, from dispatch to clean |
| `src/codex.rs`, `src/claude.rs` | The routes into the two apps; `src/round.rs` reads their session records |
| `src/ticket.rs`, `src/config.rs`, `src/globs.rs`, `src/order.rs` | Ticket files, `arcgentic.toml`, path rules, merge order |
| `src/store.rs`, `src/git.rs`, `src/gate.rs`, `src/lock.rs` | Database, Git, gates and machine-wide locks |
| `src/mcp.rs` | The same commands as tools, for a Codex lead |
| `src/doctor.rs`, `src/surface.rs`, `src/lesson.rs`, `src/refs.rs`, `src/migrate.rs` | Checks, project overview, lessons, reference index, 2.x |
| `skills/` | `lead`, `work`, `review`, `wrap-up`. The references under `lead` are the manual |
| `tests/` | Whole routes against `tests/support/fake_codex.py`, which behaves like the real app |
| `docs/tickets/` | Tickets of this repository |

2.x (Python) lives on the `2.x` branch and only gets serious fixes. Documents dated before
2026-12-24 in `docs/` describe 2.x and earlier; they are history, not instructions.

## Checks

```bash
arcgentic gate lint
```

```bash
arcgentic gate test
```

They are defined in `arcgentic.toml`. Without an installed `arcgentic`, use `cargo run -- gate test`.

## Rules

- **No hidden sessions.** Work goes to a session the user can see, or not at all. Do not add a
  fallback that runs `codex exec`, `claude -p` or an SDK.
- **No paid API calls and no service that keeps running.**
- **Sessions belong to the project of the same folder.** If Codex has no such project, refuse.
- **What a worker says about its own work is not evidence.** Commits and exit codes come from the program.
- **Refuse before changing anything,** and say what to do next.
- Write the failing test first. If the real app did something the fake one does not, teach the fake first.
- A new or changed command also changes `skills/lead/references/leading.md`, and `src/mcp.rs` if a
  Codex lead needs it.
- A change to the database is a new migration in `src/store.rs`. Published ones stay as they are.

## Releasing

The version is in `Cargo.toml`, `package.json` and the three plugin manifests; `tests/release.rs`
fails when they differ. The steps are in `docs/releases/README.md`. Pushing, tagging and publishing are the
owner's decision each time.
