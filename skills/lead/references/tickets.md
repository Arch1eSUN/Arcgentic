# Tickets and arcgentic.toml

A ticket is a Markdown file with YAML front matter. A build assigns edits to one client.
A review asks the other client to inspect a delivered commit read-only.

## Example build

Assume a fresh Git project with the configuration below committed on `main`.
Save this as `docs/tickets/T-001.md` and run `arcgentic ticket check T-001`.
The command checks readiness for dispatch. It does not run the gate.

```markdown
---
id: T-001
title: Document local setup
kind: build
to: codex
model: gpt-6.3-astra
effort: low
base: main
paths: ["docs/setup.md"]
depends_on: []
gates: [lint]
reserves: {}
---

## Background
New contributors need a way to verify local setup.

## Read first
Read the installation instructions in README.md.

## Do
Write docs/setup.md with prerequisites and a verification command.

## Do not
Include deployment instructions in the guide.

## Acceptance
The guide gives the command and its expected output.
```

To start from a draft, run `arcgentic ticket new "Document local setup" --to codex`.
It uses the current branch and all local gate names. Fill in the paths, the sections and
the blank `model` and `effort`, which a Claude ticket may leave empty. The draft has a blank
`type` as well if [your names for sessions](leading.md#setup-once-per-project) need it. IDs start at `T-001`.
The generator increments the largest numeric suffix across stored IDs and parseable
ticket files, keeping its prefix and minimum digit width.

## Front matter

“Both” means both kinds and both clients unless qualified. Unknown keys fail parsing.

| Field | Required for | Meaning | Example |
| --- | --- | --- | --- |
| `id` | Both | Unique ticket identifier used by the CLI | `T-001` |
| `title` | Both | Short description | `Document local setup` |
| `kind` | Optional | Defaults to `build` | `review` |
| `type` | Builds, if your names for sessions have `{type}` | `FEA` feature, `DES` design, `FIX` bug fix, `OPT` improvement, `REL` release, `EXP` exploration, `DOC` documentation or `RES` research. A review takes it from its target | `DOC` |
| `to` | Both | Recipient, either `codex` or `claude` | `codex` |
| `model` | Codex, both kinds | Model identifier; `arcgentic models` lists them. Empty for Claude: the model selected in the app | `gpt-6.3-astra` |
| `effort` | Codex, both kinds | Reasoning effort. For Claude `low`, `medium`, `high`, `xhigh`, `max` or empty | `low` |
| `base` | Builds, both clients | Branch to build from and merge into | `main` |
| `paths` | Builds, both clients | Allowed file patterns, defaults to `[]` | `["docs/**"]` |
| `depends_on` | Optional | IDs that must already be merged, defaults to `[]` | `[T-001]` |
| `gates` | Builds, both clients | Named acceptance checks, defaults to `[]` | `[lint]` |
| `reserves` | Optional | Number or inclusive range per resource, defaults to `{}` | `{migration: "0108-0109"}` |
| `review_of` | Reviews, both clients | ID whose delivery to inspect | `T-001` |

## Required sections

Start each heading at column one with `## `. English names ignore ASCII case.
Either language works regardless of `lang`. The first occurrence must contain
non-whitespace text before the next level-two heading or end of file. Lines starting
with three backticks after indentation toggle a fence where headings are ignored.

| English | Chinese | What to write |
| --- | --- | --- |
| Background | 背景 | Explain the problem and who encounters it. |
| Read first | 必读 | Identify the files or decisions needed for context. |
| Do | 要做 | Specify the work to carry out. |
| Do not | 不做 | Name exclusions and constraints. |
| Acceptance | 验收 | Describe how to verify the result. |

## Project configuration

The user maintains `arcgentic.toml` at the repository root. The local copy locates
tickets and supplies draft settings. For builds with a base, check reads the
configuration committed on that base, including gates and owners. Reviews use
the local copy. Unknown configuration keys fail parsing.

```toml
tickets_dir = "docs/tickets"
max_running = 3
lang = "en"

[worktree]
setup = "git status --short"

[gates.lint]
run = "git diff --check HEAD^ HEAD"
lock = "docs-lint"

[[owners]]
name = "Documentation"
to = "codex"
paths = ["docs/**"]
```

| Key | Default | Purpose |
| --- | --- | --- |
| `tickets_dir` | `"docs/tickets"` | Directory containing ticket files |
| `max_running` | `3` | Concurrent ticket limit |
| `lang` | `"en"` | Only `"zh"` selects Chinese draft headings |
| `worktree` | Empty table | New worktree settings |
| `worktree.setup` | None | Command run before sending, outside the sandbox |
| `gates` | Empty map | Named checks available to builds |
| `gates.<name>.run` | Required per gate | Command to execute |
| `gates.<name>.lock` | None | Machine-wide lock shared by commands using this name |
| `owners` | Empty list | Empty disables ownership restrictions |
| `owners[].name` | Required per owner | Label used in diagnostics |
| `owners[].to` | Required per owner | Authorized client, `codex` or `claude` |
| `owners[].paths` | Required per owner | List of patterns granted to that client |

## Path matching

Use project-relative paths with forward slashes. Quote YAML patterns.
`docs/*.md` matches `docs/setup.md` only at that depth because `*` cannot cross
a slash. `docs/**/*.md` also matches `docs/api/setup.md` because a whole
`**` segment spans zero or more directories. Use `docs/**` for the entire tree.

Two literal paths overlap only when equal. A pattern against a literal uses normal
glob matching. For two patterns, take the text before the first `*`, `?`, `[` or
`{`. If either prefix starts with the other, check reports overlap even for
`src/**/a.rs` and `src/**/b.rs`. List exact files to avoid false conflicts.

With owners configured, each ticket path needs one covering pattern for its client.
An identical pattern or owner `**` always covers it. For literal files, normal
matching also works. For a wildcard ticket path, the only additional case is an
owner's literal directory followed by `/**` where the ticket's literal prefix
starts with that directory including its trailing slash.

## When ticket check refuses

Run inside a Git repository with readable project state. Fix lookup and parsing
errors first. Cross-ticket checks use stored project records, excluding cancelled
tickets and the current ID.

| Problem | Remedy |
| --- | --- |
| Missing, unreadable or invalid configuration | Correct the local TOML and required nested keys. For a build, verify the branch exists and contains the committed configuration. |
| Missing directory, unreadable file, no matching ID or duplicate ID | Check `tickets_dir` and keep exactly one readable UTF-8 `.md` file directly there with the requested front matter ID. The filename does not determine the ID. |
| Broken front matter | Use LF endings, start at the first byte with `---`, close with another standalone `---` followed by a newline, and fix YAML, unknown keys, missing fields, types or enum values. |
| Invalid ID | Use one or more ASCII letters, one hyphen and one or more ASCII digits, such as `QA-7`. |
| Missing or empty section | Restore each required heading outside fences and fill its first occurrence. |
| Missing or empty Codex model or effort | Supply both nonempty strings, including for reviews. |
| Effort that Claude does not have | Use one of the five levels, or leave it empty. |
| Unknown `type`, or none although your names for sessions need one | Use one of the eight codes above. |
| Dependency absent or unmerged | Correct the ID or wait for merge. Remove self-dependencies. A delivery alone is insufficient. |
| Build lacks a nonempty base | Name the intended branch. |
| Build has no gates or an unknown gate | List at least one gate and ensure every name exists on the base. |
| Build has no paths | List at least one permitted file or pattern. |
| Path starts with `/` or contains a `..` segment | Rewrite it relative to the project without traversing upward. |
| Path ends in `/` or glob compilation fails | Append `**` to a directory slash or repair malformed syntax such as an unclosed character class. |
| Pattern matches root `arcgentic.toml` | Narrow the scope, even if the owner grants `**`. No ticket may edit this file. |
| No owner grants the path | Narrow the pattern or assign the build to an authorized client. |
| Path overlaps another unmerged build | Split the files into disjoint scopes or wait for merge or cancellation. |
| Invalid or backwards reservation | Use an unsigned 64-bit integer or a string containing one number or an ascending inclusive range. Quote padded numbers. |
| Reservation intersects another block under the same resource key | Move the entire range past the highest used endpoint using the suggested next number. Shared endpoints count and merged reservations remain taken. |
| Review lacks `review_of` | Supply the target ID. Build-specific checks do not apply to reviews. |
| Target has no reviewable delivery | Verify the ID and choose another non-cancelled ticket with both a recorded commit and worktree. A merge is unnecessary. |
| Target and reviewer use the same client | Switch the reviewer to the other client and fill in Codex settings if applicable. |
