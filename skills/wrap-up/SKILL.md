---
name: wrap-up
description: Use when no arcgentic ticket is open any more, when the user wants to finish, pause or stop work that was split into tickets, or asks what is done and what is left.
---

# Wrap up

1. **Tickets.** `arcgentic status` lists all of them. Each should be merged or cancelled, and
   each review `accepted`.
   - Finishing: name the ones that are not and ask what to do with them.
   - Pausing: leave them as they are and note where each stands. End the `arcgentic wait`
     commands you started. Only the user can press stop in a session that is still working.
2. **Gates.** On the base branch, run every gate once more: `arcgentic gate <name>`. Each
   ticket was tested on its own commit; this tests what they add up to.
3. **Lessons.** `arcgentic lesson` shows reasons for rejecting that came up in more than one
   ticket. Propose one fix at the source for each: a gate if a command can catch it,
   otherwise a rule in the project's `CLAUDE.md` or `AGENTS.md`. The user decides.
4. **Leftovers.** `arcgentic clean <id>` removes a finished ticket's worktree. When it refuses,
   look at what is in there and ask; `--force` deletes work. Delete temporary folders you made.
5. **Report** in the user's language:
   - each ticket with its result, commit and gate exit codes;
   - what you ran and its exit code;
   - what did not run and why;
   - what is left for the user, such as pushing, or archiving sessions in the apps.

Do not call something done without an exit code, a screenshot or real output that shows it.
Do not push, publish or deploy as part of wrapping up.
