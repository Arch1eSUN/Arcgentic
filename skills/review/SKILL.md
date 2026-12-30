---
name: review
description: Use when a message starts with "Ticket", comes from arcgentic and says "This is a read-only review", or when a ticket has "kind review".
---

# Review a delivery

The ticket file holds everything: what to look at, the original ticket, the diff and the
gate results. The lead decides what happens with your findings, so each one has to stand
on its own.

If the message asks for `arcgentic begin`, run it first and make the calls it prints. They set this
session's name by the user's own rule, and the ticket's model and effort. The app may ask the user,
and their answer decides.

**Change nothing** in the project. To try something out, work in a copy in a temporary folder and delete
that folder before your last message, build output included. If the sandbox does not let
you write, judge from the code and say so.

Read the code around the diff, not only the diff: callers, tests, and what the change
relies on. Look in this order:

1. Does it do every point under "Do" and "Acceptance" of the original ticket?
2. Which input, state or timing makes it fail?
3. Can it lose data, let someone do what they may not, or break when two run at once?
4. Would its tests still pass if the change were broken?
5. Does it change anything nobody asked for?

Leave out style and taste.

## Findings

For each one:

- file and line;
- what goes wrong, with a concrete case;
- how you know: you ran it, or you read it in the code;
- weight: must be fixed, should be fixed, or minor.

Order them by weight. Try to disprove each finding before you write it down. Leave it out
if you succeed, and mark it as a suspicion if you can neither prove nor disprove it. If
nothing is left, say plainly that you found no problem and what you checked.

End with the line the message asks for, `RESULT ticket=<id> status=done`. Finding problems
is not being blocked; blocked means that you could not review.
