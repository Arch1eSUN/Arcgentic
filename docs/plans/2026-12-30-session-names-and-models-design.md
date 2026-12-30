# Session names and models, 3.1.0

## Why

People who name their sessions by a rule of their own get sessions from arcgentic that
break it: Codex sessions are always called `T-001 Title`, and Claude sessions get
whatever the app makes up. And only Codex tickets can name a model.

## What it does

**Names.** `config.toml` in arcgentic's own folder holds what belongs to the person, not to
a project:

```toml
[sessions]
name = "{date}{n}｜{type}｜{id} {title}"
timezone = "Asia/Shanghai"
```

`{date}` is the day the session was created as `MMDD`. `{n}` counts the project's sessions
of that day in the same app from 0, archived ones included. A number that was given out is
not used again as long as its session is there. `{type}` is a new field of the ticket: FEA,
DES, FIX, OPT, REL, EXP, DOC or RES. A review takes it from the ticket it reviews.

Without the file nothing changes: Codex sessions are called `T-001 Title`, Claude sessions
keep the app's title.

**Models.** A ticket to either app may name `model` and `effort`. `dispatch`, `reject` and
`send` take `--model` and `--effort`, which they also write into the ticket file, so that
the file stays true. `revise` accepts the same change made by hand. `arcgentic models`
lists what there is to choose from.

A Codex ticket whose model changes goes on in a copy of its session.

**Checks.** `status` shows the session's name and model. `collect` says which model
answered and warns when it is not the one the ticket names.

## How each app gets there

| | Codex | Claude |
| --- | --- | --- |
| Name | Set when the session is created, before anything is sent | The session names itself: only the user can start it, and the day and number depend on when |
| Model | A setting of the session, read back after the start. Fixed from outside once the app has the session open, so a later change means a copy (`thread/fork`) with the new model | The link into the app takes none. The user picks it before pressing send, or the session switches itself |
| Which models exist | The app says | Only those that sessions on this Mac have used; the app has no list to read |

A Claude session learns both from `arcgentic begin T-001`, the first thing its message asks
for. The command finds the session in the app's own files, which it only reads, and prints
what is still to be set. When the user already chose the model, that is only the name.

## Decided against

- The template in `arcgentic.toml`: it belongs to a person, and that file to the project.
- Working out a Claude session's name at dispatch: two tickets sent together would get the
  same number, and one that is sent after midnight the wrong day.
- Writing the Claude app's files.
- Changing the model of an open Codex session. Tried on the real app on 2026-12-30: a second
  process gets `thread not found` from `thread/settings/update`, and `already has an active
  writer` when it loads the session first. A queued message cannot carry a model.
- Renaming a session that was open before it was handed a ticket.
