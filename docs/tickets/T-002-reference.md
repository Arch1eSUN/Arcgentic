---
id: T-002
title: Reference for tickets and arcgentic.toml
kind: build
to: codex
model: gpt-6.3-astra
effort: low
base: v3
paths: ["docs/reference/**"]
depends_on: []
gates: [lint]
reserves: {}
---

## Background

A lead writes tickets and a user writes `arcgentic.toml`, but the rules are only in the code.

## Read first

- `src/ticket.rs`: `Spec`, `SECTIONS`, `problems` and everything it calls, `draft`, `next_id`.
- `src/config.rs`: every field and its default.
- `src/globs.rs`: how path patterns match.
- `src/main.rs`: the commands and their help texts.

## Do

Write `docs/reference/tickets.md` in English, for someone who has never seen this project:

1. One complete example ticket that would pass `ticket check` with the example configuration below.
2. A table of every front matter field: required for which kind and client, meaning, example.
3. The five sections, with their Chinese headings, and one sentence on what belongs in each.
4. Every reason `ticket check` refuses a ticket, with the way out.
5. One complete example `arcgentic.toml` and a table of every key with its default.
6. How path patterns match, with the difference between `*` and `**`.

## Do not

- Describe only what the code does now. If code and this ticket disagree, follow the code and say so
  in your last message.
- No marketing, no roadmap, no other documents.

## Acceptance

- Every field of `Spec` and `Config` appears; no field appears that does not exist.
- Every refusal in `problems`, `build_problems`, `path_problem`, `taken` and `review_problems` is covered.
