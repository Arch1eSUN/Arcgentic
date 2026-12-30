# Arcgentic Privacy Policy

Effective date: 2026-12-30, for Arcgentic 3.1 and later 3.x

Arcgentic is a program that runs on your Mac, and a set of skills for Codex and Claude Code.

## Data collection

Arcgentic does not collect, transmit, sell, or share personal data. The program opens no network
connection of its own. It has no telemetry, analytics or advertising, and calls no AI service.

## What it hands to the apps

When you or a lead session sends a ticket, Arcgentic passes a message to the ChatGPT or Claude
desktop app on your Mac. The message names the ticket file. The session then reads that file and your
project, and its content goes to OpenAI or Anthropic under the terms and privacy settings of that app,
as with any session you start yourself. A review ticket contains the diff under review.

## What it reads

- your repository, through Git, and the ticket files and `arcgentic.toml` in it;
- the session records of the ChatGPT and Claude apps, in `~/.codex` and `~/.claude`. It follows the
  sessions that work on its tickets, and looks whether the Codex session that leads them is still
  working. To find a session you started by hand it searches the records that were
  created since the ticket was sent for that ticket's reference. It stores nothing from other sessions;
- the lists of sessions that both apps keep, for Claude the files in
  `~/Library/Application Support/Claude/claude-code-sessions`: names, folders, times and the selected
  model and effort. It uses them to number new sessions by your naming rule, to list models, and to
  show how a ticket's own session is set. It never changes these files;
- your own settings in `~/Library/Application Support/Arcgentic/config.toml`, if you made that file.

It does not read keychains, password managers, browser profiles or sign-in tokens.

## What it writes

- in `~/Library/Application Support/Arcgentic`: a database of tickets and their state, including what
  you typed into a ticket's session, copies of ticket files, reviews and the output of gates;
- in `~/.arcgentic/worktrees`: one Git worktree for each ticket until it is cleaned up;
- in your repository: ticket files, and the branches and commits of tickets;
- in a Codex `config.toml`: one section, only when you run `arcgentic mcp install`.

Gates are commands from your project. What they print, including secrets, ends up in the log of that
gate. To delete everything Arcgentic keeps, delete the first two folders.

## Background activity

Arcgentic installs no service and starts nothing at login. It runs while a command, a wait you or a
session started, or a Codex session that uses its tools is running. For a Codex lead, one small process
for each ticket it sent out stays until the result is in and the lead has dealt with it. If the lead
stops before that, the process shows a macOS notification and ends.

## Contact

For privacy questions, open an issue at https://github.com/Arch1eSUN/Arcgentic/issues
