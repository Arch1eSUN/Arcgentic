---
id: T-001
title: List what this project can already check
kind: build
to: codex
model: gpt-6.3-astra
effort: medium
base: v3
paths: ["src/surface.rs", "src/main.rs", "tests/surface.rs"]
depends_on: []
gates: [lint, test]
reserves: {}
---

## Background

A lead session should start by seeing how a project already proves its work, instead of
inventing its own checks. `arcgentic surface` prints that in one screen.

## Read first

- `src/main.rs`: how a command is declared and how `run` prints its result.
- `src/config.rs`: `Config::in_folder`, `Gate`.
- `src/git.rs`: `files`, `run`. Use these instead of starting git yourself.
- `src/flow.rs`: `is_baseline`, only to see what counts as a baseline file. Do not change this file.
- `tests/route.rs`: how the tests build a temporary repository and start the program.

## Do

1. Add `src/surface.rs` with `pub fn report(top: &Path) -> Result<String>` and a `surface`
   command in `src/main.rs` that prints it.
2. The report has these parts, in this order. A part with nothing in it says `none`.
   - `Gates`: name, command and lock of every gate in `arcgentic.toml`. When the file does not
     exist, say so in this part and still print the others.
   - `Baselines`: tracked files whose name contains `baseline`, or ends in `.snapshot` or `.snap`,
     case-insensitively.
   - `Git hooks`: active hooks. Honour `core.hooksPath`; without it use the hooks folder git
     reports (`git rev-parse --git-path hooks`). A hook counts when it is an executable file whose
     name does not end in `.sample`.
   - `CI`: tracked files directly in `.github/workflows/` ending in `.yml` or `.yaml`, plus
     `.gitlab-ci.yml` when tracked.
3. A broken `arcgentic.toml` (it exists but does not parse) is an error, not a note.
4. Add `tests/surface.rs`: one test with a repository that has all four parts, one with none of them.

## Do not

- No new dependency. No JSON output, flags or colours.
- Do not run any gate, hook or CI file.
- Do not change files outside `paths`.

## Acceptance

- `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` and `cargo test` pass.
  Cargo is at `~/.cargo/bin/cargo`; dependencies are already downloaded, so add `--offline`.
- `cargo run -- surface` in this repository lists the gates `lint` and `test` and both
  `publish-*.yml` workflows.
