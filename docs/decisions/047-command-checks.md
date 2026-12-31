# 047. Command checks: module code a blueprint command declares, run on every path in its own transaction

- **Status:** proposed
- **Date:** 2026-12-26

## Context

A command's guards read the record, its inputs, its relations, the time and the caller. Some rules need what only a
module knows. The case that asked for this (row k-move-closed-day) is a site's closed days: the setting
`calendar.closed_days` plus the holidays of the site's units in its zone, which the scheduling module reads as its
declared principal `calendar` (ADR 021 point 4). A one-off's create and a series edit refused a closed day, but the
single session's `move` did not, and it runs from the command edge, a batch, a bulk job, a flow, a cascade, a job and
a module's own unit of work. Other domains have the same shape: a visit moved onto a carer's declared day off, a booking
onto a room that is taken. Putting the calendar in the kernel would move a module's domain (unit lines, zones,
recurring holidays) into it, and guards are sync CEL that cannot read.

## Decision

1. **A command declares checks; a module provides them.** A blueprint command may list `checks: [<name>]`. Each name is
   one the module that provides the command's entity declares under `provides.checks`, with the declared principal
   (`automations.yaml` `principals`) it reads as: `{ name: <module>.<check>, principal: <id> }`. The manifest refuses an
   unknown, repeated or foreign name, a name outside the module's prefix and an undeclared principal. A check of a module
   that is off never runs, because the module's entity and commands are out of reach then.
2. **The kernel runs them on every path, in the command's transaction.** All paths that run a command end in one place
   (`s_command`): the command edge, its idempotent replay, batches and dry runs, bulk jobs and imports, cascades, flows,
   timer jobs and module units. There, after the guards, `set`, the locks and the edit check, and before the write, the
   kernel calls each declared check with the record before and as it would be written, in the command's own session
   (its transaction and its lock on the record).
3. **A check only reads, as its principal only.** It is given a unit bound to the command's session that accepts only
   its declared principal's context and refuses every write. Settings resolve as for any reader of them, on the
   command's own connection: on a second one a check would wait for ever once every other connection waits for the
   record the command holds. It reaches what that principal's policies grant, never the caller's reach and never more.
4. **Its answer.** `Refused(reason)` is a 409 with that reason, like a guard; it names what was refused (a day) and no
   other record's data. Any other error refuses the command as an internal error: what a check could not read is no
   answer about the caller's record, so it fails closed without telling why.
5. **The host installs the checks once.** `Kernel::install_checks` takes the modules' checks once; a later call changes
   nothing. A kernel with none installed refuses every command that declares one. The server installs them wherever it
   runs module code or serves routes, and refuses to start when a declared check has no module code
   (`Kernel::unhandled_checks`).
6. **First check: `scheduling.closed_day`** on the occurrence `move`: the day the session moves to, in its site's zone,
   is refused (`occurrence.closed_day`, with the day) when it is closed, unless the session allows a closed day
   (`closed_day_allowed`; a session of a series carries its series' `closed_day_policy: allow` there from when it was
   planned, and no route changes a series' policy since, so the check reads no series). A move within the same day is
   not refused for the day: nothing new is planned on it. **Added 28 Dec 2026 (k-session-planning-rights):** the check
   reads the state of the school first. Where its profile is not active, another start or a later end is refused on any
   day (`occurrence.site_closed`), a session that allows closed days included; an earlier end, and time added to a
   session under way, are not. The planning of sessions and series holds to the same rule, and says so only to who may
   make the change. A tutor's dates may change all the same: their series at such a school stop where they did.

## Consequences

- A rule that needs a module's knowledge is declared on the command and holds whoever runs it, with no route or flow to
  forget. The row flags (`can`) do not run checks: a check is judged on the write only.
- A check adds reads inside a write transaction; it must stay small (one record, one short list).
- The same holds for every unit of work module code is given (a timer job, an inbound message): it gives settings as
  well as records. The scan `one_connection` refuses kernel code that opens a connection while it holds one.
- Not done: checks on create and update; a check's own row flag.
