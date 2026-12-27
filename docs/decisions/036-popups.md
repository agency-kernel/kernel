# 036. Popups: declared as data, chosen by the server for the caller, closed per person

- **Status:** proposed (lane K-FORM, k-popup-adr)
- **Date:** 2026-12-22

## Context

An agency wants to put something in front of some people at some moment: rules to accept, sessions to complete, an
announcement between two dates. Today there is a confirm dialog and a static `notice` block. Written by hand in an
app, popups go wrong in known ways: the condition is copied per screen, "already seen" lives on one device and comes
back on another, two dialogs open at once, a blocking one hides the page that would resolve it, and the text shows a
count or a name the reader may not see.

## Decision

1. **A declaration, not code.** `packs/<pack>/popups.yaml` (format `popups/1`) lists popups; a tenant adds its own in
   the same format (decision 8). Nothing in the kernel or a renderer names one.
   ```yaml
   format: popups/1
   person: individual                     # the entity holding the caller's own person record
   popups:
     - id: sessions_to_complete           # immutable id
       revision: 1                        # raise it to ask everyone again
       as: dialog                         # dialog | sheet | banner | screen
       blocking: false
       priority: 60                       # 0-100, higher first
       on: [sign_in, { page: route.sessions }]
       for: [{ audience: [tutor] }, { audience: [coordinator] }]
       counts: { open: { entity: occurrence, filter: { field: status, op: eq, value: to_complete } } }
       when: "counts.open > 0 && 'remote' in person.modes"
       from: 2026-09-01                   # and `until`: days in the tenant's time zone, both optional
       show: until_done                   # once | every_time | daily | until_done
       snooze: { hours: 24, max: 3 }
       title: popup.sessions_to_complete.title      # i18n keys; `{open}` is a declared count
       text: popup.sessions_to_complete.text
       actions: [{ route: route.sessions, label: popup.sessions_to_complete.go }, { close: true }]
   ```
2. **Moment** (`on`): `sign_in`, `page` (a route of the pack) or `after` (a command of the pack). The client says which
   moment it is at; it can only choose among popups already meant for the caller, so a false moment gains nothing.
3. **Audience** is decided by the server from what it knows itself:
   - `for`: a list of `applies_when` conditions (ADR 011), any of which must hold. Only `audience` (the resolved
     principal's roles) and `platform` are accepted; `platform` is the client's word and only picks a presentation;
   - `when`: CEL (ADR 015), evaluated by the server only, over `person` (the caller's own person record, by its
     `self_view` or `self_update` person, read in their own full view), `counts`, `now` and `today`. Mode, programme
     and status are read here, on the record;
   - in a tenant's popup only, `units` (org units: the caller belongs to one or to a unit under it) and `people`
     (accounts of the tenant), since a pack knows no ids. Each one given must hold beside `for`: they only narrow. A
     unit counts for the roles `for` names: a coordinator of one unit who teaches in another is no coordinator there.
   Here an expression that fails counts as **false**: a popup not shown is safer than one that blocks a person by
   mistake. (A form rule fails the other way, ADR 033.)
4. **Never more than the reader may read.** A count runs through the ordinary count of that entity under the caller's
   own view, module gate and filter checks; an entity they may not view gives no popup, not a zero. A text holds only
   declared count names and fields of `person`; a field masked for the caller makes the popup not shown, and one
   the person does not read of their own record is refused when the popup is loaded or published. Texts are plain,
   never markup. The answer names no audience, unit, person, rule or other popup.
5. **One at a time.** `GET /v1/popups/now?at=…&platform=…` answers at most one dialog, sheet or screen (blocking
   ones first, then priority, then id) and at most `popups.banner_max` banners. After it is closed the client asks
   again, naming in `seen` what it closed at this moment, or an `every_time` popup would come straight back. `seen`
   only drops popups from the caller's own answer, and never a blocking one.
   Its texts are in the reader's language (`locale`, as `/v1/meta`), their placeholders beside them in `params`. The
   read writes nothing. Checks run cheapest first (dates, audience, marks, then `person`, then counts), and a
   popup has at most `popups.counts_max` counts (3).
6. **Closing is stored on the server, per person** (`popup_marks`: tenant, account, popup id, revision, shown, closed,
   snoozed until and how often, done), one row per revision:
   - `POST /v1/popups/{id}/shown | close | snooze | done`, each on the caller's own row only: the account is taken from
     the session, never from the request. Someone acting for another person, and every cause but `user`, sees no popup
     and sets no mark (as the inbox);
   - each names the `revision` the person saw; another one is `record.stale` (409), so nobody agrees to a text they
     did not read;
   - `once`: not again after it is closed or done. `daily`: not again on the tenant's day it was closed. `every_time`:
     at every moment. `until_done`: until `done` is set or `when` stops holding, whichever is first;
   - a popup not meant for the caller, unknown, switched off or outside its dates answers `record.not_found` alike;
   - closing a blocking one is refused (`popup.blocking`, 409), as is a snooze it does not declare or beyond its
     `max` (`popup.snooze_not_allowed`, 409), and `done` on one that offers no `acknowledge`
     (`popup.no_acknowledge`, 409).
7. **Blocking.** It covers the app until one of its actions is taken: `acknowledge: true` (sets `done`), or a route
   where the person makes `when` false. It is a reminder, not an access rule: the API answers as before, and what must
   be refused is refused by Cedar or a record rule. Load refuses a blocking popup that offers neither way out, that
   offers a close or a snooze, or that is `every_time` (its action would not end it). It is not answered on the pages
   its own actions lead to, and signing out always stays possible. The first `shown` and the `done` of a blocking popup
   write a trail entry (on the person's mark: popup id, revision, actor), so an agency can say who was asked and who
   agreed. A signature or a legal consent stays a `subject_only` command (ADR 004), which a popup may link to but never
   replaces.
8. **A tenant's popups.** One document per tenant (`popups/1`, with its texts per language in the document) as `draft`
   and `live`, with a version, checked at publish and written to the trail: the storage, access (`Settings`), stale
   check and later move into the config draft of ADR 030 decision 1. It may also switch a pack popup off by id, unless
   the pack marks it `locked`. A locked one also comes before every other at its moment, whatever priority an agency
   gives its own, and an agency's blocking popup must offer `acknowledge`: nobody checks that its condition ever stops
   holding. The document is read and written by a tenant-wide admin only: it may name people and units. Its condition
   may not walk a list (`all`, `exists`, `map`, `filter`; `in` stays), since nested walks cost far more than their
   length says. Its length and what can nest in it are bounded before it is parsed: the parser recurses, and a stack
   overflow stops the process. A text needs one language only, and is read in the reader's, then English, then any. A
   popup the pack no longer fits after an upgrade is not shown and takes no mark. The trail entry of a publish holds the
   document, so the words someone agreed to stay readable. The audit log (ADR 029) gets a row with the two versions and
   the typed reason, never the document, which may name people. It cannot change a pack popup's audience or text (texts:
   ADR 030 labels). Ids of the two levels never meet: a tenant's are answered with the prefix `tenant.`.
9. **Limits are declared keys** with a min and max (ADR 024): `popups.enabled` (a kill switch), `popups.live_max`,
   `popups.banner_max`, `popups.text_max`, `popups.document_max_bytes`, and for a pack's file `popups.declared_max`,
   `popups.counts_max` and `popups.condition_max_length`. A tenant can only lower them.
10. **The renderer** draws the answer with the shared overlay (focus in, Tab kept inside, Escape closes a popup that is
    not blocking, focus back to the opener, `aria-modal`, a labelled dialog); a banner is a polite live region. It
    waits while a form has unsaved input or another dialog is open, and asks at its three moments only, never on a
    timer. If the read fails, the app goes on without a popup.

## Alternatives considered

- **Popups as messages in the inbox:** a message is sent once to a known person; a popup is a condition evaluated when
  they arrive, with nothing to send or retract.
- **Conditions evaluated in the client:** every popup and its audience would be sent to everybody.
- **Closing kept on the device:** it returns on the next device, and nobody can say who acknowledged.
- **Marking `shown` inside the read:** a prefetch or a retry would count as shown.
- **The full ordered queue in the answer:** stale after the first action, and it lists what is waiting for the person.

## Consequences

- Two kernel tenant tables (`popups`, `popup_marks`) under forced RLS, one migration (`0075_popups.sql`), new routes and
  a contract change. `popup_marks` is personal data and follows the person's export and erasure.
- A tenant's popup may name `people` (account ids): an erase (ADR 048) takes the id out of the draft and the live
  document. In the trail of its publishes the id stays, and names nobody.
- A kernel resource `Popup` in Cedar, whose owner is the caller, like `Inbox`; a pack that grants nothing has no popups.
- Every sign-in and page change adds a request; most end at the dates, audience and marks checks.
- Not here: the console's editor, targeting by behaviour (clicks, time on page), and A/B variants.

## How it is enforced or revisited

- Load and publish: a refusal test per rule (unknown route, command, role, entity or field, a blocking popup without a
  way out, an ambiguous or caller-supplied target, a placeholder that is not declared, a missing text).
- Kernel and server: a role outside `for` gets nothing; a count follows a narrower reader's view; an entity they may
  not view gives no popup; a masked field gives no popup; closing touches only the caller's row, and another
  account still sees the popup; another tenant's document and marks are never read; someone acting for a person sees
  none; each `show` value and the snooze limit over a moved clock; a blocking popup cannot be closed and is absent on
  its action's page; the trail entry of a blocking one.
- Mutations in `tests/mutations.d/kform.yaml`: audience, own mark only, tenant, count under the reader's view,
  blocking not closable.
- Revisit if the read shows up in latency measurements, or when popups must react to events while a page is open.
