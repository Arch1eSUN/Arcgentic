---
name: work
description: Use when a message starts with "Ticket T-012, round 1, from arcgentic" (any id or round) and the ticket is a build, meaning it names a git worktree to work in.
---

# Work on a ticket

Another session leads and will read your diff. It cannot see this conversation, only what
you change and your last message.

1. **Set up the session first** if the message asks for `arcgentic begin`: run it and make
   the calls it prints. The name follows the user's own rule for sessions; the model and
   effort are the ticket's. The app may ask the user, and their answer decides.
2. **Read** the ticket file the message names, all of it, then everything under its "Read
   first". From round 2 on, the message lists what the lead wants changed: settle every
   point, and say so if you think one is wrong.
3. **Work in the worktree** the message names and run every command there. The folder this
   session opened in is the main checkout. Leave it alone.
4. **Change only the ticket's `paths`.** If the work needs another file, stop as blocked and
   name the file. `arcgentic.toml` is never yours to change.
5. **Stay with the ticket.** Mention other problems you notice in your last message; do not
   fix them.
6. **Check it yourself** against "Acceptance", with the project's own commands. If the
   sandbox stops a check, such as network access or a simulator, say which one did not run.
   Do not look for a way around it.
7. **Do not** commit, push, switch branches, rename the session in any other way, or
   regenerate a baseline or snapshot. arcgentic commits and runs the gates.
8. **Delete** temporary folders you made outside the worktree.

What the user types into this session counts more than the ticket. Repeat it in your last
message, because the lead may not know about it.

Stop as blocked when the ticket is unclear, contradicts the code, or when two attempts at
the same problem got nowhere. Say what you tried. A good question beats a wrong guess.

## Last message

In the ticket's language: what you changed and why, each check you ran with its exit code,
what you did not run and why, and what the lead should look at closely. If the message
asked for a background command before the end, start it now. Then the last line, exactly:

```text
RESULT ticket=T-012 status=done
```

or

```text
RESULT ticket=T-012 status=blocked reason=<one sentence>
```
