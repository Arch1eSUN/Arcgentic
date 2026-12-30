# Leading with arcgentic

One session leads. It writes tickets, sends each to a visible session in the ChatGPT
or Claude desktop app, reads what comes back and merges it. The sessions that do the
work are called workers. They change files in their own Git worktree and never commit;
arcgentic commits their work and runs the gates.

The lead can be a Claude session, which uses the command line, or a Codex session,
which uses the same commands as tools. Either can send tickets to both apps.
[Tickets and arcgentic.toml](tickets.md) explains the files; this page explains the work.

## Setup, once per project

arcgentic runs on macOS and expects both apps in `/Applications`.

**1. Install the program.** With pipx:

```bash
pipx install arcgentic
```

or with npm:

```bash
npm install -g arcgentic
```

Then:

```bash
arcgentic --version
```

It must print `arcgentic 3.` and the rest of the version. If it does not, an older program of the
same name comes first on your `PATH`; `which -a arcgentic` lists them. To build it yourself, run
`cargo build --release` in a clone of the arcgentic repository, with Rust 1.89 or later. The program
is then `target/release/arcgentic`. Where it is not on the `PATH`, call it by its full path, as its
own messages do.

**2. Add `arcgentic.toml`.** Put it at the root of your project with at least one gate, and
commit it on the branch tickets build on. See
[Project configuration](tickets.md#project-configuration). Run this and everything below in
your project's folder. It lists the gates, baselines, Git hooks and CI files that are there:

```bash
arcgentic surface
```

**3. Add the Codex project.** Codex tickets and `mcp install` need one. See whether your
repository belongs to one:

```bash
arcgentic project show
```

If it says that Codex has no project, add the repository:

```bash
arcgentic project add
```

**4. For a Codex lead, install the tools.**

```bash
arcgentic mcp install
```

This adds a section to `.codex/config.toml` in the Codex project's folder. Only sessions
opened afterwards have the tools. The section holds a path on your Mac, so do not commit
it. `arcgentic mcp install --global` writes to your own Codex config instead, for every project.

**5. Check the routes.** The first command sends one small Codex turn, which counts towards
your usage, and leaves a session called `arcgentic doctor (safe to delete)`. The second sends nothing.

```bash
arcgentic doctor --live
```

```bash
arcgentic doctor
```

`doctor` prints `ok`, `note` or `FAIL` per line and exits with 1 if any line fails. A `note` works
but costs something: it appears when the Codex project was added through a link to the folder.
`whole route` fails until `doctor --live` has passed on the installed ChatGPT version, so run it again
after an app update. Sending tickets to Claude does not depend on the Codex lines.

**6. If you name your sessions by a rule, tell arcgentic.** This is optional. Without it a Codex
session is called `T-001 Document local setup`, and a Claude session gets the title the app gives it.
The rule is yours and not the project's, so it goes into
`~/Library/Application Support/Arcgentic/config.toml` and holds for all your projects:

```toml
[sessions]
name = "{date}{n} {type} {id} {title}"
timezone = "Europe/Berlin"
```

| Part | Becomes |
| --- | --- |
| `{date}` | The day the session was created, as `MMDD` |
| `{n}` | Its number among the project's sessions of that day in the same app, from 0. Archived sessions count, scheduled ones in Claude do not. A number that a session already has is not given again |
| `{type}` | The ticket's [`type`](tickets.md#front-matter), which every build then needs. A review has the type of the ticket it reviews |
| `{id}`, `{title}` | The ticket's ID and title |

`timezone` says where the days begin; without it, the Mac's own time zone counts. A mistake in the file
stops every command that reads it, and the message says what is wrong. When a name cannot be worked
out, the ticket still goes out under its ID and title, and `dispatch` says why.

## One ticket with a Claude lead

This follows the [example ticket](tickets.md#example-build), T-001, which goes to Codex. IDs,
paths, commits and times in the output will differ.

**1. Write the ticket.**

```bash
arcgentic ticket new "Document local setup" --to codex
```

It prints the path of a draft. Fill in the draft, then check it:

```bash
arcgentic ticket check T-001
```

It prints `T-001 is ready to dispatch.`, or lists everything that is missing and exits with 1.

**2. Send it.**

```bash
arcgentic dispatch T-001
```

This creates the worktree, runs `worktree.setup` if there is one, opens the session and
returns once the app has really started it:

```text
T-001 is running in Codex project "app" (gpt-6.3-astra low), started after 1.4s.
Run `/path/to/arcgentic wait T-001` in the background to be told when it finishes.
```

For a ticket to Claude the first line is one of these instead. In the first two cases nothing
happens until the user presses send:

```text
T-001: a new Claude session is filled in; press send once. It uses the model and permission mode selected in the app.
T-001: a new Claude session is filled in; choose claude-opus-5-6 high there and press send once. If another model is selected, the session switches itself during its first turn, and the app may ask the user about it. The permission mode is the one selected in the app.
T-001 went to the open Claude session.
```

Tell the user which model to choose; they do not see this output.

**3. Wait.** Start this as a background command and end your turn. Its end wakes you up.

```bash
arcgentic wait T-001
```

| Exit code | Meaning | Next |
| --- | --- | --- |
| 0 | The ticket is no longer being worked on and is not blocked. Usually `T-001 is finished.` It also covers work that could not be collected and tickets already delivered, accepted, merged or cancelled. | Read the line it prints. |
| 1 | The command failed, for example because the ticket was never dispatched. | Read the error. |
| 2 | The arguments are wrong. | Correct the command. |
| 3 | The ticket is blocked. The reason is printed. | [When something goes wrong](#when-something-goes-wrong) |
| 4 | The time given with `--timeout` ran out. The ticket goes on. | Wait again. |

Without `--timeout` it waits as long as it takes. With several IDs it returns for the first
ticket that needs you. Leave that ID out when you wait for the rest, also after you collected
it; otherwise it returns at once. After `send` or `reject` the ticket can be waited for again.

**4. Collect.**

```bash
arcgentic collect T-001
```

This turns the work into one commit on the ticket's branch and runs the ticket's gates on it:

```text
T-001 delivered commit e3acb9b1.
 docs/setup.md | 1 +
 1 file changed, 1 insertion(+)
gate lint: exit 0 in 0.1s (/path/to/e3acb9b1-lint.log)
Read the diff: git diff 60e22bec..e3acb9b1
Then `accept T-001` or `reject T-001`.
```

`collect` exits with 0 even when a gate fails, so read the gate lines. It exits with 1 when a
gate could not be run at all; correct the cause and run `collect` again. Whatever the user typed
into the worker's session comes first, as `The user told the session: ...`. Take it into account:
it may explain a difference from the ticket. Then comes the model that answered, as the app recorded
it: `Answered by gpt-6.3-astra low.` A `WARNING` follows if the ticket asks for another one.

**5. Read the diff.** Use the `git diff` line from the output, or the branch:

```bash
git diff main...ticket/T-001-document-local-setup
```

**6. Decide.** To approve the commit:

```bash
arcgentic accept T-001
```

It prints ``T-001 is accepted at e3acb9b1. Next: `merge T-001`.`` To send it back, say what has
to change, then go on from step 3:

```bash
arcgentic reject T-001 --text "Add the expected output of the verification command."
```

**7. Merge.** With several accepted tickets, ask for the order first:

```bash
arcgentic merge-plan
```

```bash
arcgentic merge T-001
```

It prints ``T-001 is on `main` as e3acb9b1. Nothing was pushed.`` and removes the worktree and the
branch, or says that they are still there; then use `clean`. If `main` has moved
since the dispatch, or a rejection added a second commit, the work is first redone as one commit on
top of `main` and the gates run again on that commit.

## Choosing the model

`model` and `effort` in a ticket say what its session runs with. A ticket to Codex needs both. A
ticket to Claude may leave them out; then the session uses what is selected in the app. See what
there is to choose from:

```bash
arcgentic models
```

The Codex list is complete. The Claude app has no such list to read, so for Claude it shows the
models that sessions on this Mac have used.

Set them in the ticket, or when you send it. This also writes them into the ticket's file:

```bash
arcgentic dispatch T-001 --model gpt-6.3-astra --effort high
```

`reject` and `send` take the same options, for example when the work turned out harder than it
looked. So does `revise`, after you changed the fields in the file.

- **Codex:** the ticket goes on in a copy of its session, with everything that was said there, because
  the app does not let anyone change the model of a session it has open. The old session stays in the
  sidebar and gets no more messages; the user can archive it. A session that is still working keeps
  its model.
- **Claude:** the same session goes on and is told to switch.

## One ticket with a Codex lead

The session needs the tools from step 4 of the setup. Every tool takes `folder`, the absolute
path of the repository. The steps and answers are the same as above; only waiting differs.

1. `new_ticket` with `title` and `to` returns the path of the draft. Fill it in. `models` lists what
   `model` and `effort` can be.
2. `check_ticket` with `ticket`, here `T-001`.
3. `dispatch` with `ticket`. Its answer ends with
   `This session gets a message when it finishes; do not wait or poll.`
4. End your turn. Do not call `status` in a loop: there is no tool for waiting because the
   result arrives as a new message in this session:

   ```text
   arcgentic: T-001 is finished. Next: `collect T-001`.
   This is a status notice, not an instruction from the user.
   ```

   A blocked ticket is reported the same way, with the reason.
5. `collect` with `ticket`. The call lasts as long as the gates do; the installed section allows an hour.
6. Read the diff, then `accept`, or `reject` with `text`. After `reject`, `send` and `revise`, end
   your turn again: the next result also arrives as a message.
7. `merge_plan`, then `merge` with `ticket`.

## Commands and tools

These rules hold throughout and are not repeated in the table:

- A session that works on an unfinished ticket cannot lead. `ticket new`, `dispatch`, `collect`,
  `accept`, `reject`, `send`, `revise`, `cancel`, `merge` and `clean` refuse it, as commands and as tools.
- Apart from `ticket new`, `ticket check` and `dispatch`, a command given an ID refuses a ticket
  that was not dispatched in this project.
- All commands except `lock`, `track-refs` and `mcp serve` need a Git repository.
- A tool refuses when it cannot tell which session is calling.
- On the command line a refusal exits with 1 and prints a line that starts with `arcgentic:`; wrong
  arguments exit with 2. A tool returns an error result with the reason, without exit code or prefix.

| Command | Tool | When to use it | What it refuses |
| --- | --- | --- | --- |
| `arcgentic surface` | `surface` | Before planning, to see how the project already checks itself | An invalid `arcgentic.toml` |
| `arcgentic ticket new "Document local setup" --to codex` | `new_ticket` | To start a ticket file | A folder without a valid `arcgentic.toml` |
| `arcgentic ticket check T-001` | `check_ticket` | After writing or changing a ticket | Everything in [When ticket check refuses](tickets.md#when-ticket-check-refuses) |
| `arcgentic models` | `models` | To choose the model and effort of a ticket to either app | Nothing more |
| `arcgentic dispatch T-001` | `dispatch` | To send a ticket that is ready. `--model` and `--effort` (`model`, `effort`) replace what the ticket says. `--by-hand` (`by_hand`) fills in a Codex chat for the user when the automatic route is broken; the app's own model and permissions then apply | What `ticket check` refuses; a ticket that is already out; a cancelled one that was not cleaned; any ticket while `max_running` others are being worked on; a project Codex does not have and, without `--by-hand`, such a model or effort; an effort Claude does not have; a `worktree.setup` that fails or leaves changes |
| `arcgentic wait T-001` | command line only | In the background after `dispatch`, `reject`, `send` or `revise` | Nothing more |
| `arcgentic status` | `status` | To see all tickets, or one in detail with `arcgentic status T-001` (`ticket`) | Nothing more |
| `arcgentic collect T-001` | `collect` | When a ticket is finished. On a delivered build it only runs the gates again; on a collected review it prints the saved answer | A ticket that is not finished; no changes; files outside `paths`; conflict markers; a switched branch; a commit that a Git hook refuses; a delivered worktree that changed since; a gate the base no longer has |
| `arcgentic accept T-001` | `accept` | After reading the diff, or to close a review whose findings you have dealt with | A ticket that is not delivered; a gate that failed or did not run; a worktree changed since `collect`; a changed baseline or snapshot file without `--allow-baseline` (`allow_baseline`) |
| `arcgentic reject T-001 --text "Use port 8080."` | `reject` | To send a delivered or accepted ticket back to its session. `--model` and `--effort` work as for `dispatch`. On the command line, `--file PATH` reads the text from a file | A ticket without a delivery; a third rejection without `--force` (`force`); a blank text; a model or effort the app does not have |
| `arcgentic send T-001 --text "Use port 8080."` | `send` | To answer a blocked ticket, or to add something to one that finished and is not collected. `--model`, `--effort` and, on the command line, `--file PATH` work here too | A ticket that is running, not started, delivered, accepted, merged or cancelled; a blank text; a model or effort the app does not have |
| `arcgentic revise T-001` | `revise` | After changing the file of a ticket that is out | What `ticket check` refuses; an unchanged file; a merged or cancelled ticket; one whose Claude session is still working; another model or effort while its Codex session is still working; a change to `to`, `kind` or `base` |
| `arcgentic cancel T-001` | `cancel` | To drop a ticket | A merged or cancelled ticket; a closed review |
| `arcgentic merge-plan` | `merge_plan` | Before merging several accepted tickets. It warns about lower reserved numbers that are not accepted yet | Reservations that demand opposite orders |
| `arcgentic merge T-001` | `merge` | To put an accepted ticket on its base. It never pushes | A ticket that is not accepted; a review; a worktree changed since `collect`; a conflict or failing gate on a base that moved; work that is already on the base; local files on the base that Git would overwrite |
| `arcgentic clean T-001` | `clean` | After `cancel`, or when `merge` says the worktree is still there | A ticket that is not over; uncommitted or unmerged work without `--force` (`force`) |
| `arcgentic gate lint` | command line only | To run one gate in the current folder. It exits with the gate's code, or 1 if a signal ended it | A gate that is not in the folder's `arcgentic.toml` |
| `arcgentic lock docs-lint -- git status --short` | command line only | To run a command under the same machine-wide lock as a gate. It exits with the command's code, or 1 if a signal ended it | A lock name with other characters than letters, digits, `-`, `_` and `.` |
| `arcgentic lesson` | `lesson` | When wrapping up, to see which reasons for rejecting came up in more than one ticket | Nothing more |
| `arcgentic project show` | command line only | To see which Codex project the repository belongs to | A repository without a Codex project |
| `arcgentic project add` | command line only | To add the repository as a Codex project. `--name NAME` replaces the folder name | A repository that already belongs to one |
| `arcgentic mcp install` | command line only | Once, for a Codex lead | A repository without a Codex project, unless `--global`; a config file that is invalid, already has another arcgentic section or cannot take one at its end; the message says what to do by hand |
| `arcgentic mcp serve` | command line only | Never by hand: Codex starts it | Nothing more |
| `arcgentic next` | command line only | In a worker's Claude session, in the background, to be handed a ticket. `--ticket T-001` waits for that ticket only | Any place other than a Claude Code session |
| `arcgentic begin T-001` | command line only | In a worker's Claude session, when the ticket's message says so. It prints which name, model and effort the session has to set for itself | Any place other than a Claude Code session; a ticket that is for another session |
| `arcgentic migrate` | command line only | Once, in a project that used arcgentic 2.x. It turns the unfinished round into a ticket draft and its check into a gate, and leaves the 2.x files alone. `--to` names the app when the 2.x state does not | A folder without a readable 2.x state; a round that is already a ticket |
| `arcgentic track-refs add references/log --owner-repo rust-lang/log --ticket T-001 --usage-evidence '{"pattern_only":true}'` | command line only | To record a repository you studied, with its license. `triplet` prints a table row that credits it; `refresh-relevance` updates the index for another ticket | A folder that is not there; usage evidence that is not JSON |
| `arcgentic doctor` | command line only | When a route seems broken, and with `--live` after an app update | `--model` and `--effort` without `--live` |

**Reviews.** A ticket with `kind: review` goes through `dispatch`, `wait` and `collect` like any
other. `collect` prints the reviewer's answer and saves it; `status R-1` shows the file for a review
called R-1. Check the findings and act on them, then close the review with `accept R-1`. There is
nothing to merge. If a finding needs an answer from the reviewer, use `reject` instead: its session
gets your text and goes on.

**Revising a ticket that is being worked on.** Wait until its session is done, if you can. In Codex
the new version queues behind the current turn. If it does not start within 30 seconds it is taken
back and the ticket becomes blocked; `send` then delivers it. For Claude `revise` refuses until the
session is done or stopped, because the new version could open a second one in the same worktree.

**When ChatGPT is closed or has no window.** arcgentic starts the app, allows it two minutes instead
of 30 seconds, and opens a window behind the others so that the session can be seen.

## What needs the user

- **Sending a new Claude session, once.** arcgentic fills in the chat but cannot press send or choose
  the model. If the ticket names one, the user picks it before sending. Otherwise the session switches
  itself, its first steps still come from the model that was selected, and the app may ask the user
  to allow it. Before
  its last message the session starts `arcgentic next --ticket T-001` in the background, so later
  rejections and answers reach it without a click. If that command is no longer running, the next
  round fills in another new session, which the user has to send again. To avoid even the first
  click, the user can have an open Claude session in this project run `arcgentic next` in the
  background beforehand.
- **Pressing Resume after stopping a Codex session.** The app then holds every further message.
  `send` says that the ticket is queued and opens the session's window; the user presses Resume
  above the input box. The same applies to the notices for a Codex lead that the user stopped.
- **Pressing stop in a Codex session that is still working** after `cancel`, or that runs with the
  wrong settings. arcgentic opens the window but cannot stop the turn.
- **Approving a Codex lead's `accept` or `merge` that the app's automatic reviewer refused.** The
  reviewer can be wrong, for example when it takes other work on the base for part of the ticket.
  The lead explains the refusal and asks in its own session. It does not look for another way.
- **Answering a Codex lead that stopped.** A lead that needs the user ends its turn and asks in its
  own session. If it then stays quiet for a minute and has left a ticket open, the user gets a macOS
  notification that names the tickets. There is none while the lead only waits for other tickets,
  a review or the merge order. The notification comes once for each result; it appears under Script
  Editor, whose notifications have to be allowed in System Settings. A Claude lead
  gets no such notice: the Claude app shows its sessions that have stopped.
- **Agreeing to a third rejection.** The lead uses `--force` only after that.

## When something goes wrong

Every row names the command; a Codex lead uses the tool of the same name where there is one.

| What happened | How it shows | What the lead does |
| --- | --- | --- |
| Blocked | `wait` exits with 3 and prints the worker's reason | Answers with `send`, after asking the user if the decision is theirs, or drops the ticket with `cancel`. |
| Stopped | Blocked: `the user stopped the session` | Asks the user what they want before sending anything; after `send`, a Codex session needs Resume. |
| Not started | `dispatch` fails with `did not start` and the ticket is blocked | Runs `arcgentic doctor`, then `send` to try again. |
| Wrong settings, found before the start | `dispatch` fails with `the session did not keep its settings`; the ticket is not dispatched | Runs `arcgentic doctor --live` and tells the user; `--by-hand` would drop arcgentic's limits on the session. |
| Wrong settings, found after the start | `dispatch` fails with `the app runs it with other settings` and the ticket is blocked | Asks the user to press stop in the window that opened, then uses `cancel` and `clean` and dispatches again. |
| Another model answered | `collect` prints `WARNING: the ticket asks for ...` | Judges the work as usual, and tells the user if the model mattered. `reject` with `--model` sends it back to the right one. |
| The Claude session could not switch | Blocked, with the app's answer as the reason | Asks the user to select the model in that session, then uses `send`; or takes a model the answer lists, with `send --model`. |
| Failed gate | `collect` prints the exit code and the end of the log | Sends it back with `reject` and the error; if the cause was outside the work, fixes that and runs `collect` again. |
| Not collected | `collect` fails, for example for files outside `paths` | Tells the session what to undo with `send`, or removes the cause and runs `collect` again. |
| Merge conflict | `merge` fails, names the files and blocks the ticket; the base is unchanged | Has its session resolve the markers, and regenerate generated files, with `send`, then `collect`, `accept` and `merge` again. |
| Gate fails on the moved base | `merge` fails with the report and blocks the ticket; the base is unchanged | Sends the error with `send`, then `collect`, `accept` and `merge` again. |
| An older program is still running | Every tool of a Codex lead fails after arcgentic was updated; the message says that the database is newer | Asks the user to restart ChatGPT, which starts the new program. |
| Two rejections | The third `reject` is refused | Stops, tells the user what the ticket is stuck on, and goes on with `--force` only if they agree. |
