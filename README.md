# Arcgentic

<p align="center">
  <img src="https://raw.githubusercontent.com/Arch1eSUN/Arcgentic/main/assets/arcgentic-logo.png" alt="Arcgentic logo" width="168">
</p>

> **One session leads. It splits the work into tickets, hands them to Codex and Claude sessions
> you can watch, and merges only what passed your checks and its own reading.**

**中文文档 -> [README.zh-CN.md](https://github.com/Arch1eSUN/Arcgentic/blob/main/README.zh-CN.md)**

[![license](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/Arch1eSUN/Arcgentic/blob/main/LICENSE)
[![PyPI](https://img.shields.io/pypi/v/arcgentic.svg)](https://pypi.org/project/arcgentic/)
[![npm](https://img.shields.io/npm/v/arcgentic.svg)](https://www.npmjs.com/package/arcgentic)

You plan something in Claude. The backend should go to Codex, the interface should stay with
Claude, and someone has to check both. Without a tool you carry prompts and results between two
apps by hand, and "done" means that an assistant said so.

With Arcgentic the session you planned in becomes the lead:

```text
You and the lead agree on a plan
-> the lead writes tickets: what to do, what not to do, which files, how it is checked
-> each ticket opens as a normal session in the ChatGPT or Claude desktop app
-> you can watch it, type into it or stop it
-> arcgentic commits the result and runs your project's gates on that commit
-> the lead reads the diff, then accepts it or sends it back with reasons
-> accepted tickets are merged one at a time, and the gates run again if the base moved
```

## A bridge between two apps

Codex sessions live in the ChatGPT app and Claude sessions in the Claude app, and neither app can
reach the other. Arcgentic carries tickets, answers and results between them. A Claude session can
lead, and so can a Codex session. Either can send tickets to both.

![A Claude session and a Codex session on either side of a bridge: tickets go one way, results come back](https://raw.githubusercontent.com/Arch1eSUN/Arcgentic/main/assets/bridge.png)

| What crosses the bridge | When it goes to Codex | When it goes to Claude |
| --- | --- | --- |
| A new ticket | A session opens and starts by itself | The message is filled in and you press send once |
| A rejection or an answer | The worker goes on with everything it already knows | The same |
| The result, back to the lead | It arrives in the lead's session as a message | The lead's waiting command ends, which wakes it up |

Nothing is copied by hand, and there is no server or API key in between. Arcgentic uses the links and
the local interface the two apps already have, and reads the session records they keep on your Mac.

## What it holds on to

- **You see every session.** Nothing runs through a hidden `codex exec` or `claude -p`. Codex
  sessions appear under the Codex project of the same folder.
- **Exit codes come from the program.** The session that did the work does not commit and does not
  report its own test results. Arcgentic runs the gates on the exact commit that would be merged.
- **Each ticket has its own Git worktree and its own files.** Two tickets that could touch the same
  file are refused before they start. So are two that claim the same migration number.
- **Heavy checks wait for each other.** Gates that share a lock never run at the same time on your
  Mac, whichever project or session starts them.
- **It never pushes.** Merging is local. Publishing stays with you.
- **It calls no paid API.** All the thinking happens in the Codex and Claude sessions you already
  pay for.

## What you need

- macOS, on Apple silicon or Intel
- a Git repository
- the ChatGPT desktop app with Codex, the Claude desktop app, or both

2.x runs on other systems and stays available: `pipx install 'arcgentic<3'`.

## Install

**1. The program.** With pipx:

```bash
pipx install arcgentic
```

or with npm:

```bash
npm install -g arcgentic
```

Both install the same program.

**2. The skills,** which teach a session how to lead, work, review and wrap up. In Claude Code:

```bash
claude plugin marketplace add Arch1eSUN/Arcgentic
```

```bash
claude plugin install arcgentic@arc-studio
```

In Codex:

```bash
codex plugin marketplace add Arch1eSUN/Arcgentic
```

```bash
codex plugin add arcgentic@arc-studio
```

**3. Your project's checks.** Put an `arcgentic.toml` at the root of the repository and commit it:

```toml
tickets_dir = "docs/tickets"

[gates.test]
run = "npm test"
lock = "tests"
```

`arcgentic surface` lists the checks a project already has, and the lead can propose this file.

**4. The routes.** This says what works and what is missing:

```bash
arcgentic doctor
```

## Start

Open a session in your project and say:

```text
Lead this with Arcgentic: split the work into tickets and hand them out.
```

Everything the lead then does is also a command you can run yourself:

```text
arcgentic ticket new "Add the export endpoint" --to codex
arcgentic ticket check T-001
arcgentic dispatch T-001
arcgentic wait T-001
arcgentic collect T-001
arcgentic accept T-001
arcgentic merge T-001
```

**You choose the models.** The lead shows the model and effort of each ticket when it splits the
work, and one sentence from you changes them, for Codex and for Claude. A ticket that turns out
harder can go on with a stronger model. `arcgentic models` lists what there is.

**Sessions can follow your own names.** If you name sessions by a rule, such as date, number and type,
write it once into a small file and every session a ticket opens follows it. The
[setup steps](https://github.com/Arch1eSUN/Arcgentic/blob/main/skills/lead/references/leading.md#setup-once-per-project)
show how.

[Leading with arcgentic](https://github.com/Arch1eSUN/Arcgentic/blob/main/skills/lead/references/leading.md)
goes through a whole ticket, every command and what to do when something goes wrong.
[Tickets and arcgentic.toml](https://github.com/Arch1eSUN/Arcgentic/blob/main/skills/lead/references/tickets.md)
describes both files.

## What still needs you

- **Press send once for a new Claude session,** and pick its model there first. Arcgentic can fill
  in the message, but neither send it nor pick the model. Later rounds of the same ticket arrive by
  themselves.
- **Press Resume** in a Codex session you stopped, before it takes another message.
- **Decide.** The lead asks you when a ticket is stuck, when a choice is yours, and before a third
  rejection. When a Codex lead has stopped and is waiting for you, you get a macOS notification.

## When it is not worth it

Every new session reads itself in first, which costs tens of thousands of tokens. A change you can
finish in a few minutes belongs in the session you are in.

## Known limits

- **The Codex route relies on parts of the ChatGPT app that OpenAI has not documented,** so an app
  update can break it. `arcgentic doctor --live` checks the whole route with one small Codex turn.
  If it is broken, `dispatch --by-hand` fills in the session and you press send.
- **3.x is young.** It was built with its own tickets and then used on a second, larger project: Claude
  leading Codex, Codex leading Claude, tickets in parallel, reviews and work sent back. It has not been
  through many other projects yet.
- **A Codex worker can only write to its own worktree and temporary folders,** but it can read the
  rest of your Mac. A Claude worker has the permissions of the mode selected in the app; Arcgentic cannot set them.

## Coming from 2.x

The five fixed roles are gone. A ticket now says who does what. In a project with an unfinished 2.x
round, run:

```bash
arcgentic migrate
```

It turns the round into a ticket draft and its check into a gate, says what it could not carry over
and leaves your 2.x files as they are. The old commands print what replaced them. The
[release notes](https://github.com/Arch1eSUN/Arcgentic/blob/main/docs/releases/v3.0.0.md) have
the full list.

## Feedback

[Open an issue](https://github.com/Arch1eSUN/Arcgentic/issues) with what you asked for, where it got
stuck and the output of `arcgentic doctor`.

## License

[MIT](https://github.com/Arch1eSUN/Arcgentic/blob/main/LICENSE) - Copyright (c) 2026 Arc Studio
