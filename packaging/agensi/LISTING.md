# Agensi listing copy

Copy for the free Agensi listing. Upload artifact:
`packaging/agensi/dist/arcgentic-agensi.zip` (SKILL.md + LICENSE at the root).

The text here and in `arcgentic/SKILL.md` describes 3.0. Upload it when 3.0.0 is out, not during the
beta: until then the published listing describes 2.x, which is what a plain install gives.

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

## Long description

Arcgentic is an open-source (MIT) program and plugin for macOS. When a plan is too big for one session, the session you planned in becomes the lead. It writes tickets, and each ticket opens as a normal session in the ChatGPT or Claude desktop app, where you can watch it, type into it or stop it.

How a ticket goes:

1. The lead writes what to do, what not to do, which files may change and how it is checked.
2. A Codex or Claude session does the work in its own Git worktree.
3. Arcgentic commits the result and runs your project's gates on that commit.
4. The lead reads the diff, then accepts it or sends it back with reasons.
5. Accepted tickets are merged one at a time. Nothing is pushed.

This listing is the entry skill. It explains when Arcgentic fits and how to install the program and the plugin.

Best for people who use Codex and Claude side by side on real projects. Not meant for changes you can finish in a few minutes.

- GitHub: https://github.com/Arch1eSUN/Arcgentic
- PyPI: https://pypi.org/project/arcgentic/
- npm: https://www.npmjs.com/package/arcgentic

## Tags

claude-code, codex, code-review, software-audit, workflow, ai-coding-agents, developer-tools, mcp

## Compatible agents

Claude Code, Codex

## Submitted listing (2026-10-02, describes 2.x)

Submitted for review on 2026-10-02 as a free listing. Agensi auto-generates most of the
listing from the zip (block description, demo session, tags, permissions, FAQ). These
auto-generated claims were wrong and were corrected before submission. Re-check them
whenever the zip is re-uploaded:

- Permissions: auto-detect ticked **Terminal / Shell**; the entry skill runs no commands,
  so only **Read Files** is ticked (it checks whether the plugin is installed).
- FAQ "what is included": claimed a "proprietary harness configuration". It is MIT and free,
  and the package is only SKILL.md + LICENSE.
- FAQ "is install automated": claimed the CLI "installs the necessary Node.js plugins". The
  user runs the install commands; nothing is installed without their go-ahead.
- FAQ "updates": claimed updates come through Agensi. The plugin updates via the Claude Code
  plugin marketplace, npm, and PyPI; only this entry skill updates on Agensi.
- Frameworks text: claimed Node.js is needed for plugin management. Only the Codex npm
  install needs Node.js 18+; the CLI and MCP panel need Python 3.13+.
- Demo result: added the optional Test role and the first-run session-mode recommendation.

Known platform behaviour that cannot be edited from the form: the live preview attaches an
auto-generated "example file" PDF to the demo session and says the skill writes it into the
workspace. The known-limitations text states that the skill writes no files.
