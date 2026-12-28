# 049. Sessions in a person's own calendar: one way, their own sessions, gone when access is

- **Status:** proposed
- **Date:** 2026-12-27

## Context

People want their sessions in the calendar they already use. That calendar is outside the product: it may be shared with
a family or an employer, and it is read on devices nobody here controls. Many sessions concern minors. What is written
there has to be the least that is useful, and has to go when the session or the person's access to it goes.

This is built on a simulator first. Google and Microsoft are adapters of their own later (rows `c-calendar-google` and
`c-calendar-microsoft`), with each person's token (ADR 037 decision 4). Until
then a provider is reached with the agency's key and the person's id. The row that brings the tokens changes what a
provider gets (`adapter_calendar::Account`), and nothing on the kernel's side of the port.

## Decision

1. **One way.** Sessions go out. Nothing changed in the outside calendar comes back. The port is
   `kernel_api::calendar::Calendar`: `put(person, entry)` and `remove(person, key)`, both safe to repeat, and `stamp()`, which changes when
   everything has to be written again. A round reads the stamp before it writes.
2. **Three have to agree.** The agency connects a provider (kind `calendar`, ADR 037) and lists the roles that may use it
   (`calendar_sync.roles`, none by default). Then each person connects their own calendar, signed in as themself. Staff
   cannot connect it for them and see only that it is connected.
3. **Only what they take part in and may see.** A session is written when the person gives it, stands in, receives it or
   takes part, and when the kernel would show it to them now: it is read under their own rights, not the system's.
   A coordinator who can see every session of a site gets only their own.
   A guardian gets none of their child's sessions in this version.
4. **The pack says what an entry is.** `packs/<pack>/calendar.yaml` names the entity, its start and end, the field that
   tells the kinds apart, the states that take it off, and which fields or joined records name who takes part. Each kind
   lists the roles it is offered to, so nobody is asked about a kind they never have. A pack without the file has no
   calendar sync.
5. **The least is written.** An entry has its time, the name of its kind in the person's language and a link into the
   product, which asks for a sign-in. The agency can add the title and the place (`calendar_sync.shows`, empty by default).
   Both are `confirm: true` (ADR 041 point 5): a title can name a pupil and a place tells where a child is. No field
   of its own for someone else's name, no note and no reason for an absence can be added at all: a pack that names one in
   `calendar.yaml` does not load.
6. **What the person chooses.** Which kinds (all they are offered, at first) and a reminder, one of the agency's
   `calendar_sync.reminders` in minutes, or none. A change takes effect at the next round.
7. **A key that names nothing.** The outside calendar knows an entry by a random id made for it. The same id is used for
   as long as the entry lives: a session moved is one entry with another time, never two.
8. **Read afresh, never remembered.** Every `calendar_sync.sync_minutes` (15) a person's round lists what should be there, from
   `calendar_sync.days_back` (7) to `calendar_sync.days_ahead` (60), and compares it with `calendar_entries`, one row for each
   entry there or on its way. What is missing is added, what changed is written again, what should not be there is removed.
   So a session cancelled, a kind switched off, a role ended or a right withdrawn needs no signal of its own, and none
   is lost. One round at a time looks at a person, under a lease. An entry whose session is over and past `calendar_sync.days_back` stays in the calendar, and its row goes.
9. **A row stays until its removal is accepted.** It is written before the call, so an entry that may have arrived is
   always known. A call that fails is tried again, each time a little later (`automations.retry_base_seconds` and
   `automations.retry_max_seconds`), and never given up: `automations.max_attempts` does not count here.
10. **Disconnecting asks one question.** Keep what is in the calendar, or delete it. Deleting goes on until the calendar
    has accepted each removal; then the link goes. Keeping drops the rows at once and calls nothing.
    When the person loses access (their last role ends, their role is no longer listed, their record is closed), it is
    not a choice: what is still to come is removed. Sessions already over stay, and their rows go: this is the one case
    where the days back of point 8 do not count.
    While the agency's connection is off, or tested again after a new key, nothing can be called: rows and link wait, and
    everything is put right once it is on. With another provider, the entries stay where they are and the person is
    told to delete them by hand and to connect again.
11. **Progress is counted.** `GET /v1/me/calendar` answers, for each kind, how many entries are there, on their way or
    refused, and when the last round ended. An error is a declared code, never the provider's words.
12. **One gate.** `adapter-calendar` holds the only way out, and drops a title or a place the agency did not choose
    whatever it is given. While the connection is in `testing` nobody can connect a calendar and nothing is written: the
    kind has no recipients (ADR 037 decision 1). No title, time or address is logged.
    One person's trouble (their yes taken back) never marks the agency's connection as failing.

## The parts

| Part | What |
|---|---|
| 1 | The port, the gate, the simulator, `calendar_sync.shows`, `calendar.yaml` and its checks at load |
| 2 | The other settings, `calendar_links` and `calendar_entries`, the round, the removals, the erase of both tables (ADR 048) |
| 3 | The routes `/v1/me/calendar` and the block on the web and on phones |

## Consequences

- A withdrawn right is seen at the next round, so an entry can outlive it by `calendar_sync.sync_minutes`, longer when the
  provider is down.
- ADR 037 decision 4 deletes a person's token when their last role ends. A removal then needs a token that is gone. The
  row that brings the tokens has to keep it for these removals alone, for a few days at most, and say so there.
- A new key is taken for the same account at the provider. An agency that moves to another account there leaves the
  entries of the old one behind, and a removal of one of them is answered as done by the new one. The help of the key
  says to have people disconnect first.
- What a person copied out of their calendar, or a calendar they shared, is out of reach. The connect screen says it.
- It says "tested on a simulator" until a real run.

## Rejected

- **A secret address the calendar subscribes to (iCal).** Whoever has the address reads it for as long as it lives, and
  calendars refresh it when they like, some once a day: a withdrawn right would show for that long.
- **An event for each change.** Each way to lose access would need its own, and one forgotten is a pupil's session left
  in someone's calendar.
- **The session's own id as key.** It would tie the entry to our records for anyone who reads both.
- **Everything the person may see.** Staff would fill their calendar with other people's sessions.
