# Agensi listing copy

Copy for the free Agensi listing. Upload artifact:
`packaging/agensi/dist/arcgentic-agensi.zip` (SKILL.md + LICENSE at the root).

The text here and in `arcgentic/SKILL.md` describes 3.0, and is what the listing shows since 2026-12-25.

Rebuild the zip after editing `arcgentic/SKILL.md`:

```bash
cd packaging/agensi && rm -rf dist && mkdir dist && cp ../../LICENSE arcgentic/ && (cd arcgentic && zip -X -q ../dist/arcgentic-agensi.zip SKILL.md LICENSE) && rm arcgentic/LICENSE
```

## Title

Arcgentic: split work between Codex and Claude sessions

## Price

Free

## Short description

One lead session splits the work into tickets, hands them to visible Codex and Claude sessions, and merges only what passed your checks and its own reading.

## What it does

- Tells you whether your plan is worth splitting between Codex and Claude sessions
- Checks whether the Arcgentic plugin is installed and switches to its lead skill if it is
- Shows the install commands for the free, open-source Mac program and its skills
- Explains how one lead session hands out tickets to sessions you can watch
- Explains how your project's checks run on every result before it is merged

## Full description

No links to other websites: the form refuses them. Name the repository instead.

You plan something in Claude. The backend should go to Codex, the interface should stay with Claude, and someone has to check both. Without a tool you carry prompts and results between two apps by hand, and "done" means that an assistant said so.

Arcgentic is a free, open-source (MIT) program and plugin for macOS that does the carrying. The session you planned in becomes the lead. It writes tickets, and each ticket opens as a normal session in the ChatGPT or Claude desktop app, where you can watch it, type into it or stop it.

This listing is the entry skill. It tells you when Arcgentic fits and how to install it. The program and the skills that do the work are not in this package. They come from GitHub (repository Arch1eSUN/Arcgentic), PyPI and npm.

The rest of the description (How it works, Frameworks & tools, Why this beats prompting it yourself, Use cases, Known limitations) follows the README: "What it holds on to", "What you need", "What still needs you" and "Known limits".

## Requires

macOS only; ChatGPT desktop app with Codex or Claude desktop app; Git; pipx or npm

## Tags

ai-agents, claude-code, codex, code-review, llm-ops

## Compatible agents

Claude Code, Codex

## Uploading a new version

Agensi: Creator Studio, the pencil next to the listing, "Replace Skill ZIP". History: v1.0 (2026-10-02,
Arcgentic 2.x), v3.0 (2026-12-25, Arcgentic 3.0).

- The ZIP goes through a security scan and review (24-48 hours by their word, minutes for v3.0). The version
  before it stays available until then. Every other field is public as soon as you submit.
- After an upload Agensi fills in fields by itself and gets things wrong. Overwrite "What it does",
  "Who it's for" and "Technical details", and check these:
  - Permissions: only **Read Files** is ticked. The entry skill runs no commands; it looks whether the
    plugin is installed.
  - "Requires" is emptied by an upload. Add the items above again.
  - FAQ: the package is SKILL.md and LICENSE, not the program. Nothing is installed without the user's
    go-ahead. Updates of the program come from PyPI and npm, those of its skills from the plugin.
- The address of the page follows the title some minutes later, and the old address redirects. Now:
  `agensi.io/skills/arcgentic-split-work-between-codex-and-claude-sessions`.
- The creator bio next to the listing is a separate text: Dashboard, Settings, Bio.
