---
name: arcgentic
description: Use when the user mentions Arcgentic, or wants to split a plan between Codex and Claude sessions, hand part of the work to the other app, or run several coding sessions in parallel and merge only what was checked. Explains what Arcgentic is, when it fits, and how to install it on macOS.
license: MIT
---

# Arcgentic

Arcgentic lets one session lead. The session where the plan was made splits the work into tickets and
hands each one to a visible session in the ChatGPT or Claude desktop app. A program commits every
result and runs the project's checks on that commit. The lead reads the diff, then accepts it or sends
it back, and accepted work is merged one ticket at a time.

This skill is the **entry point** listed on Agensi. The program and the skills that do the work are in
the open-source project (MIT). This skill does not contain them. It tells you when Arcgentic fits and
how to install it.

- Source of truth: https://github.com/Arch1eSUN/Arcgentic
- PyPI: https://pypi.org/project/arcgentic/
- npm: https://www.npmjs.com/package/arcgentic

## When to use it

Good fit:

- a plan that is too big for one session, with parts that can be built separately;
- work where one part should go to Codex and another to Claude;
- changes where a mistake is expensive and the other vendor's model should review the diff;
- projects with tests or lint that every result has to pass.

Not a good fit: a change the current session can finish in a few minutes. Every new session reads
itself in first, which costs tens of thousands of tokens.

## What to do when this skill triggers

1. Look for the `arcgentic` plugin. Its skills are `lead`, `work`, `review` and `wrap-up`. If it is
   installed, use its `lead` skill and stop reading here.
2. Otherwise explain what Arcgentic does and show the steps below. Let the user run them. Do not
   install anything without the user's go-ahead.

## Install

It needs macOS, a Git repository, and the ChatGPT desktop app with Codex, the Claude desktop app, or
both.

The program, with one of these:

```bash
pipx install arcgentic
```

```bash
npm install -g arcgentic
```

`arcgentic --version` has to print 3.x.

The skills in Claude Code:

```bash
claude plugin marketplace add Arch1eSUN/Arcgentic
```

```bash
claude plugin install arcgentic@arc-studio
```

The skills in Codex:

```bash
codex plugin marketplace add Arch1eSUN/Arcgentic
```

```bash
codex plugin add arcgentic@arc-studio
```

Then, in a new session in the project:

```text
Lead this with Arcgentic: split the work into tickets and hand them out.
```

## License

MIT. See `LICENSE` in this package and in the GitHub repository.
