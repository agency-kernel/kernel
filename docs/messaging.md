# Messaging

How the platform sends messages: once per flow step and recipient, to a contact point the person gave for that purpose,
and never to a real person from a non-production tenant. Guards: GM2, GM3 (send half), GM4, GM6, GM8, GQ6 in
[guards.md](guards.md); lesson S17 in [lessons.md](lessons.md) and this branch's findings in
[lessons.d/feat-messaging-delivery.md](lessons.d/feat-messaging-delivery.md). ADRs 003, 006, 008, 010, 023, 024.

## Path of a message

```
command / timer / flow step ──(same transaction)──▶ deliveries row (pending)
                                                        │ Dispatcher: claim with lease (SKIP LOCKED)
                                                        ▼
                     resolve recipient ─▶ route (environment) ─▶ quiet hours ─▶ variant
                                                        │ reserve: rate limit (locked) + guarded lease touch
                                                        │ send(idempotency key)
                                                        ▼
                      sent │ pending (retry, backoff) │ unknown ─▶ checking (lookup) │ dead │ refused
```

1. **Enqueue.** A module returns `Write::Deliver(DeliveryIntent)` in its `Records::batch`. The kernel checks that the
   step is declared (`messaging.unknown_step`), that the params are exactly the step's payload with their declared
   types (`messaging.payload_invalid`), and that targets use the pack's vocabulary (`targets.yaml`, `config.unknown_target`; the audience is the dispatcher's), then
   inserts one `deliveries` row **in the command's transaction**. Only system principals (timers, flows, webhooks)
   enqueue: a user command notifies through a flow step, so no request can message whoever it likes.
2. **Exactly once.** The unique index `deliveries_once` is
   `(tenant, flow, step, recipient, channel, record, occurrence key)`; the insert is `ON CONFLICT DO NOTHING`.
   A replayed command, event or timer writes nothing. No code checks for duplicates: the index refuses them, and
   `exactly_once_depends_on_the_unique_key` shows the replay test failing when the index is dropped.
3. **Claim.** `Dispatcher::dispatch_once(tenant)` claims up to `messaging.dispatch_batch` due rows (`pending` with
   `next_at <= now`, or `sending` whose lease expired) with `FOR UPDATE SKIP LOCKED` in a materialised CTE (an
   `IN (SELECT ... LIMIT)` subquery runs once per partition of the partitioned table and claimed more than the
   batch), sets its lease (`messaging.lease_seconds`) and `attempts + 1`. Two dispatchers never hold the same row.
   A row claimed more than `messaging.max_attempts` times (a poison row that kills its worker) is dead-lettered at
   claim with `messaging.attempts_exhausted`, unless its last send may have arrived (below): that is asked first.
   A round starts rows for `workers.agency_seconds` at most: the rest is given back, the attempt not counted, and the
   next agency has its turn. A provider that hangs delays its own agency.
4. **Prepare.** Recipient resolution, environment routing, quiet hours, template variant (below). A quiet-hours
   hold moves `next_at` and gives the attempt back; a refusal ends the row with a reason code; a template without
   a matching variant is dead with `messaging.no_variant`.
5. **Reserve**, in one transaction right before the send: under a per-recipient advisory lock, the hourly limit
   counts rows sent in the last hour **and rows other dispatchers are sending** (deferred with
   `messaging.rate_limited` when full); then the lease is touched, only if it is still ours and not expired
   (`lease_until > now()`), and the reached party, route, mode and variant are stamped. No row back from the touch:
   the dispatcher skips the row (`LostLease`) and never sends it.
6. **Send** with `idempotency_key = "<tenant>/<delivery id>"`. The key is stable across retries and dispatchers.
   A send has half the lease at most, then its result is unknown (below): no other dispatcher takes a row whose send
   is still running. An adapter's own time limit is shorter than half the default lease, so that it can say more.
7. **Mark.** Every mark is guarded by `lease_owner = me AND state = <leased>`; a dispatcher whose lease is gone gets
   `LostLease` and changes nothing, but for a receipt: it proves the send, so it marks a row whose result nobody
   knows, whoever holds that row. Outage (`Unavailable`, `Internal`) → `pending` after
   `retry_base * 2^(attempt-1)` capped at `messaging.retry_max_seconds`, or `dead` with
   `messaging.attempts_exhausted` after `messaging.max_attempts`; `Unavailable` with `messaging.result_unknown` →
   `unknown` (below); any other error → `dead` with the adapter's reason. DB checks keep `sending`/`checking` ⇔
   lease set and `sent` ⇔ `sent_at` set.

**One row's failure is that row's.** An error while handling a row (a database error, a bug) releases it for a
retry with `messaging.dispatch_failed`, dead after the cap, and the round goes on with the other rows.

**Fair rounds.** `dispatch_all` gives every tenant one bounded round per pass; the host loop calls it again.
`drain(tenant)` (test API) loops one tenant until nothing is due.

**Crash between send and mark.** Reserve writes the reason `messaging.result_unknown` on the row it lets go, and every
mark replaces it. The reason keeps the number of sends and the provider that got the last one. A row claimed with that reason was let go by a dispatcher that died before its mark: it goes to
`unknown` (below) and is never sent again blindly, as most providers do not drop a repeat. The same holds when the
database refuses the mark. A dispatcher that dies before reserve leaves no such reason, and the next claim sends.
The guarantee is "at most once, unless the adapter says the provider never got it";
`crash_between_send_and_mark_is_one_message` checks it, and that the crashed dispatcher, back with its stale claim,
makes no call. The price: with an adapter that cannot look a message up, such a row ends `dead` after the cap, and
somebody has to check with the reader.

**Unknown results.** A send that may have arrived (for example a timeout after the request was written) is not
retried blindly. The row goes to `unknown`; the next rounds claim it as `checking` (a second queue on the same
table) and ask the adapter that sent it (`Channels::lookup`, by idempotency key): found → `sent` with its receipt;
not found → `pending` and sent again with the same key; still unknown → `unknown` after the backoff, dead after the
cap. Adapters without a status API answer "still unknown" by default.

The questions are counted apart from the sends, up to `messaging.max_attempts` too: a message that never arrived has
every send it had left. Only the provider that got it is asked. When the agency changed its provider meanwhile, nobody
can tell, as the new one truthfully never saw it. A row that ends `dead` so says `last: messaging.result_unknown`, and
it counts as reached for the other rows of the same message (a guardian with two children).

## Who a step reaches (`kernel/src/messaging/recipient_sets.rs`)

A step names one Party (`to: <uuid field>`) or, in an automation, several sets:

```yaml
recipients:
  - field: provider_id                       # what `to` does
  - related: { entity: participation, by: occurrence_id, party: party_id, where: { role: [beneficiary] } }
  - staff: { roles: [coordinator], at: site_id }
  - guardians_of: beneficiary_id             # every guardian, whether or not the Party can be reached
  - family_of: { party: beneficiary_id }     # every guardian, or the Party when nobody is their guardian
  - through: { on: engagement_id, field: referent_id }   # one reference away
```

`except: [provider_id]` leaves out of a `related` or `family_of` set whoever these uuid fields of the step's own record name, when
another message tells them. A Party whose only guardian is left out has a guardian all the same, so gets nothing
instead. `related` can also ask more of each person: `person: { entity: individual, by: actor_id,
where: { volunteer_roles: [civic_service] } }` keeps those with one record of their own that holds one of the values of
every field listed. The fields are closed lists (one value or several) and no internal ones; a value that is no option is refused at load.

The sets are worked out when the message is queued, in the transaction of its cause, read as the kernel inside the
tenant. An empty field gives nobody. Each person gets one row per step, whatever number of sets name them. Staff are the
members holding one of the roles over the record's unit: by the units their membership manages (`scope`), or its own
unit when it manages none. A step that would reach more than `messaging.recipients_max` people (default 200, 1 to 2000,
an agency sets its own) is refused with `messaging.too_many_recipients` and reaches nobody; the job is a dead letter.

Load refuses a set whose entity, field or role the pack does not declare, whose `by` does not reference the step's
entity, whose `at` is not an org unit, or that reads an internal field (only the Party in `to` or `field` may be one).
A blueprint timer's step says `to`.

`except_actor: true` leaves out the person whose act caused the message. It is refused at load on a timed trigger
(nobody acts) and with `fallback: guardian` (whom that reaches is known at send time only, and may be the actor: name
`guardians_of`).

`unless` leaves out whoever already did what the message asks, read when it is queued:

```yaml
unless:
  - { entity: report_section, by: occurrence_id, party: author_id, where: { status: [submitted, validated] } }
  - { entity: report, by: occurrence_id, where: { status: [signed] } }   # no party: one such row, and nobody is told
```

Use it rather than the automation's `when` for what one person did: `when` decides whether the run happens, and a run is
on the record's history, where everyone who sees the record could read who was late. A run that leaves everyone out looks
like any other. `party` may be an internal field, `by` and the fields of `where` may not. Load also refuses a value the
field cannot hold, a blueprint timer's step, and `fallback: guardian` (name `guardians_of`).

`honours` leaves out whoever turned the message off in their own settings record (G35), read when it is queued:

```yaml
honours: { entity: notification_setting, party: actor_id, field: session_reminders }
```

A person is left out when a row of `entity` whose `party` names them holds false in the bool `field`; with no row, the
field's declared default decides (load refuses a field without a true or false default). Like `unless`, a run that
leaves somebody out looks like any other, and nothing records who turned what off. The kernel reads the row itself, as
it reads a contact point: the pack's policies keep the record to its owner, staff included. Load refuses it on a
blueprint timer's step and with `fallback: guardian` (the guardian is somebody else). The tutoring pack's session
reminders honour `session_reminders` and its report reminders `report_reminders`; the hours before a session
(`session_reminder_hours`) are not read yet. A job keeps the version it was planned with (ADR 008), so a reminder
planned before a new version adds `honours` still reaches everyone it named until it runs; only jobs planned after it
leave anybody out (a timing change re-plans pending jobs; adding `honours` does not).

A command that writes to one person may honour their choice too:

```yaml
honours:
  who: author_id
  choice: { entity: notification_setting, party: actor_id, field: report_reminders }
  refused: report_section.reminders_off
```

It is refused (409) with that reason while the person `who` names has the choice off. The choice is read after the
caller's right to run the command on that record, so whoever may only read it gets the same refusal (403) either way,
and before anything is written. So staff who ask an author for a report (`remind`) read that nothing was sent and reach
them another way; in bulk that line alone is refused, and no pause starts. This is the one place where somebody learns
of another person's setting: who may run the command on that record, when they run it. The row's `_can` flag does not
follow it, so the button stays and says why. The message honours the same choice, should it change in between.

Being named is not being allowed. When an automation's message is sent, whoever it reaches must be able to view its
record under their own live access, a guardian under theirs and not the child's; else the row is `refused` with
`messaging.recipient_not_allowed`. A person with no membership views nothing. Blueprint timers and the kernel's own
sends (sign-up codes) are not held to it, nor is what an `erase_asked` automation sends: it reaches the person alone, or
their guardian in their place, and says the day alone: a step with anything else (a name, a link, a reply address, an
address or a setting) is refused at load.

So a set reaches no further than the pack's policies. In the tutoring pack a session is viewed by its own tutor and pupil
(a guardian for theirs), by its staff and by the people on its roster, but for a field event, whose record holds its
budget; a substitute views it from 24 hours before it starts. With `fallback: guardian` the first guardian with a contact is chosen, then judged; no other one is tried.

`address: email` sends to the address in this text field (`format: email`) of the step's own record, not to a contact
point: someone just invited has none. It is read when the message is sent and never stored, so a corrected address is
followed. It reaches the one person of a field, with no fallback, never on an inbox channel, and an opt-out still wins.
That person need not view the record, for they have no access yet: whoever writes the record chooses the address, and the
text shows them only fields that are not internal. The channel is `email`, and stays so when the agency sends the message
on another one: no other provider gets the address.

Any step may say when its message is still worth sending, judged when it is sent: a message may wait for the morning, or
for the hourly limit. `while_in: [open]` names the states its record must still be in, and `until: expires_at` one of the
record's times, after which it is too late. A message that tells that very time is also too late when the record has
another one by then (a session that moved has its own message and its own reminder). It is refused with
`messaging.no_longer_due`: an invitation withdrawn overnight, a reminder of a cancelled meeting. An invitation still open
whose own time ran out while it waited is refused with `messaging.ran_out`: its person was told nothing, so staff see it. It is
judged when the message is prepared and again once its turn has come, just before it leaves.

Two limits. A job runs the version of the automation it was planned with, so a meeting planned before its reminder said
this keeps the old reminder. And a session moved, then moved back after its held reminder was refused, is not reminded
again of the first time: that reminder's job has run.

`still` asks the same of the rows around the record, when the message is queued and again just before it leaves:

```yaml
still:
  none:
    - { entity: participation, by: occurrence_id, party: party_id, where: { joined_at: { set: true } } }
```

A reminder to join is not queued for someone who has joined, and one that waited is refused with
`messaging.no_longer_due` once they have. `none`: no such row; `some`: at least one, for each entry. `by` references the
step's record (an index starts with it, or with `party`); `party`, when given, names the person the message is for, also when a guardian is
reached in their place. With `guardians_of`, `family_of` or `staff` the message is for the guardian or the coordinator
themselves: a `party` that names the pupil or the tutor never matches them, so leave `party` out there. `where` lists a field's values, or asks whether it has one (`{ set: true }`, `{ set: false }`).
No field of the row is internal, but `party`: a message that comes, or does not, tells what the row holds. Rows are
those of the agency alone, and an agency cannot change what a pack asks here. `unless` leaves people out one by one when
the automation runs and is not asked again; `still` is for what may change while the message waits.

`reply_to` names one person (`{ field: provider_id }` or a `through`): replies go to their own contact point on the
same channel and purpose. It is read when the message is sent and never stored; everyone reached learns it, so an
internal field is refused at load. A person who opted out, or may no longer view the record, gets no replies and the
message goes without. A step that declares `reply_to` shares that person's address with everyone it reaches: ask the
owner before you ship one.

`once: true` sends a step to each person once for its record, however often the automation runs on it (a report handed in
again after it was sent back), across the versions the automation has had. One that was refused or given up reached
nobody, so a later run writes again. Without it each run writes again.

A staff copy is a second `notify` of the same automation: its own people, template and delivery. `link: { page:
page.sessions, arg: id }` fills the template's one `link` variable with `<messaging.app_url>#/<page>?<arg>=<record>`,
the form the app opens. `messaging.app_url` is the platform's (no agency redirects its people) and must be a plain
https address; without it a message with a link is dead with `messaging.no_app_url`. The loader checks the page's name,
not that the app has it. The link names no agency: the app opens it in the one the device last used. It is made when
the message is sent and when the inbox shows it, never stored; once the address is removed the inbox shows no link (the
message still opens its record).

Two more arguments serve someone who is signed out, as an invited person is. `agency: agency` adds `&agency=<tenant id>`,
so the app knows the agency before it asks for a sign-in. `fields: { n: round }` adds the record's own number as it is
when the message is sent; only a step with an `address` has it, since no inbox shows that message. A link is no secret:
its page asks for whatever right it needs.

Invitations use all three: the tutoring pack writes to the invitation's `email` when staff run `invite` or `resend`, with
one welcome per `kind` (empty reads the staff one). `resend` raises the invitation's `round`, which the link carries, and
`POST /v1/sign-in/invitations/{id}/redeem` with `{ "round": 2 }` refuses an older one (`identity.invitation_replaced`).
Without a body it means round 1. `GET /v1/sign-in/invitations/{id}?round=2` tells the page, before any sign-in, who
invites and as what. Sent during quiet hours, an invitation waits for the morning like any
other email. A message that fails leaves the invitation open, and staff see it among the failed
messages.

`names` puts people's names in the text: `names: { tutor_name: provider_label }`, a text variable and a label of the
step's record that holds a person's display (`person_names` in `messaging.yaml` says whose). The record is read as the
person who gets the message, by the same read as the app's record screen, so a message never names someone that screen
does not: the reader may view that person, or the label is shown to them (`shown_to`: the people the
record names; `read: kernel`: every reader). Otherwise, and for someone with no
record, the text says the pack's `unknown` word in the reader's language. Names are read when the message is sent and
again when the inbox shows it, never stored with the delivery, so a correction, an erasure or a lost right is followed.

`settings: { help_link: help.link }` puts a setting of the agency in the text, read at the same two moments. The setting is
a `text` key with the format `code`, `https`, `phone` or `short_line`. While it is empty the message is dead with `messaging.setting_empty`: it is
never sent with a gap. `help.link` is the agency's help page, the one its apps show (ADR 030).

One message per person reached: two pupils with one guardian give two rows and one message. The second row is `refused`
with `messaging.already_reached` once the first is sent, and waits while the first is on its way.

## The standard texts (`packs/tutoring/messaging.yaml`)

One template per message type, in every language of the pack, whether or not an automation sends it yet: a feature that
sends one names its key. Adding a message is data: the entry, its name (`message_name.*`) and its texts in `i18n/`. A key
never names a role, a kind or another targeting value (`config.target_in_name`); where only the wording differs by such a
value, use a variant. `crates/manifest/tests/message_texts_render.rs` renders each with sample data.

## Which are not sent at all (`kernel/src/messaging/switch.rs`)

`messaging.off` (tenant, default none) lists the templates an agency does not send. It is read when a message is sent:
one queued before the switch does not go either, its row ends `refused` with `messaging.switched_off`, and switching the
message on again does not send it late. A template with `required: true` in `messaging.yaml` cannot be switched off
(`messaging.always_sent`); a value stored before it was declared so is ignored. The pack marks the sign-up code so, and
does not load otherwise.

## From whom, on what channel (`kernel/src/messaging/channels.rs`)

- `messaging.sender_name`: the name an agency's messages come from, `Message.sender_name` for the adapter. One line, at
  most 60 characters, no control or invisible character: an adapter puts it in a header.
- A step goes out on its `channel` and on each one in `also: [email]`: one message on each, with its own contact point,
  quiet hours, hourly limit and text. A step with an `address` has no `also`.
- `offered: [email]` on a step: those of its channels it goes out on only once an agency asks, `"email": "email"` in
  `messaging.channels`. A copy for staff offers all its channels: it is off until then, and
  leaves no line in the record's history (its run is skipped, `automation.not_asked`). A `required` template cannot.
- `messaging.channels` `{ template: { one of the pack's channels: the agency's } }`: another channel, a list of them
  (`"in_app": ["in_app", "email"]`), or `[]` for none in place of that one. Each channel gets the message once, whatever
  names it. It is applied when the message is queued. Refused: an undeclared template or channel
  (`messaging.channel_unknown`), and a value that leaves any step of the message on no channel
  (`messaging.no_channel`): a message is switched off in `messaging.off`. A replay after a change queues nothing: a row
  of the same step, person and occurrence on another channel is met first (the unique key covers the same channel).
  A pupil with an address of their own gets a message sent to them there too: name the family (`family_of`) in a step
  that goes out by email.

## In whose words (`kernel/src/messaging/texts.rs`)

An agency may word a message itself: `messaging.texts`, a tenant setting `{ template: { variant: { channel: {
language: text } } } }`, so drafts, publish, history and restore are those of any setting. What is not there reads the
pack's text; taking an entry out is the return to standard.

- Refused when it is set, in a draft too: a template, variant, channel or language nobody declared
  (`messaging.text_unknown`), a blank text (`text_empty`), one over `messaging.text_max_length` (`text_too_long`), a
  placeholder that is not one of the template's variables (`text_unknown_variable`), and one without
  a variable the template says every text `shows`, such as a sign-up code (`text_lacks_variable`). That message is sent
  by `Dispatcher::send_now` with the agency's words too.
- Chosen when the message is sent, along the reader's language (`fr-CA`, `fr`, English): at each step the agency's
  text, then the pack's. An agency that wrote English only does not turn its French messages English.
- `Message.text` is that text filled in and escaped for the channel, words and values alike: an adapter sends it as it
  is. `None`: the pack's text. A text that names a variable the message no longer carries is not used.
  The agency's own line breaks stay (`<br>` in HTML); one inside a value becomes a space.

The app's inbox (`GET /v1/inbox`) carries the agency's words as `text`, finished and plain; the client shows them in
place of the template. A link variable is written out there as the whole address, as in the standard text, and is empty
when the platform has no address of its app.

A read answers the newest messages; `?before=<sent_at>&before_id=<id>` of the last one shown reads the older ones, under
the same walls. It also gives the agency's `messaging.inbox_badge_max` (99, from 9 to 999), the highest unread count the
bell, a navigation item and the inbox write out. The block shows its messages by day with `group_by_day: true`.

`GET /v1/config/messages` (whoever may view the settings; `locale` for the names) lists every template with its
variables and, per channel and language, the standard text and the agency's: `texts` for the variant without a
condition, `variants` for the others. It gives the number of test recipients, never their addresses.

## Which were not sent (`kernel/src/messaging/failed.rs`)

`GET /v1/messages/failed`: the `refused` and `dead` rows, newest first, at most `messaging.failed_max`, `more` when
there are others (or the scan stopped at `messaging.inbox_scan_max`). For whoever may view the agency's `Settings`,
each row under their own view of its record. It names the recipient by id and gives the reason's code with the
parameters `attempts`, `last`, `channel`, `purpose` and `template` only: never an address, the message's parameters or
a provider's words. `messaging.already_reached` is not a failure, nor are `messaging.switched_off` and
`messaging.no_longer_due` (`messaging.ran_out` is one). Not listed: a row whose step has left the manifest
(no entity to check the view on), and a step refused before it queued anything (`messaging.too_many_recipients`,
seen on its automation job).

`GET /v1/settings/connections/{kind}/deliveries` (`kernel/src/connections/log.rs`) lists every message of one channel,
whatever became of it, by the same read and under the same walls, at most `connections.log_max`. It names no recipient.

## Where they are reached (`kernel/src/messaging/recipients.rs`)

Resolved at dispatch time from the kernel table `contact_points` (party, channel, value, verified, purposes,
preferred, opted_out). No address is stored in the outbox, and login identifiers are never read
(`messaging_reads_no_login_identifiers`).

- Inbox channels (`messaging.inbox_channels`, default `in_app`) reach the party itself, no contact point needed.
- Otherwise the party's verified point for the channel that carries the step's purpose, preferred first.
- None, and the step says `fallback: guardian`: a guardian's point (guardians are memberships whose `children`
  contain the party). The message uses the `audience: guardian` variant. An opted-out party is never reached through
  the guardian.
- Else the row is `refused` with `messaging.opted_out` or `messaging.no_contact_point` (`party`, `channel`,
  `purpose`).
- An email address in a domain of `messaging.unsent_domains` (a list, empty by default), or in a domain below one, is
  refused with `messaging.unsent_domain`. Nobody is reached instead. It is for addresses made for children with no
  mailbox behind them, and covers every step. An agency's list replaces the pack's; there is no platform list, which any
  agency could empty. Sign-in codes are outside it: they go to the address the person typed to prove it is theirs.

The reached Party's language (x-locale-per-person) is read in the same transaction from where the pack keeps it:
`messaging.yaml` `recipient_locale: { entity, party, field }` (tutoring: the `locale` of the individual whose
`actor_id` is the Party). The first record in id order whose field holds a language tag gives `Message.locale`,
canonical; no declaration, no record, or an empty or malformed value gives `None`, the pack's default language. It is
the reached Party's own: a guardian reached for a pupil reads their own language. `/test/messages` renders each
message in it unless the reader asks for a `?locale=`.
A valid tag the pack has no texts for (a free-text locale field holding `de`) reads the pack's default text, as
`label_in` falls back key by key.

## Environment rule (`kernel_api::messaging::route`)

Each adapter declares `mode()`: `capture`, `sandbox` or `live`. The tenant's environment comes from the control plane
(`test`, `staging`, `production`).

| Environment | Adapter reached | Otherwise |
|---|---|---|
| production | any mode | |
| staging | sandbox adapter, recipient in `messaging.test_recipients` | capture |
| test | never (capture adapter only) | capture |
| no adapter for the channel | | capture |

Capture is the default and the fallback. Live adapters refuse a message whose environment is not production
(`messaging.live_outside_production`): a second wall if the rule is ever bypassed.

## Templates (`packs/<pack>/messaging.yaml`)

```yaml
format: messaging/1
channels: [in_app, sms, email]
purposes: [session_updates, billing, emergency]
templates:
  - key: message.occurrence.provider_late
    variables: { title: text, starts_at: time }
    variants:
      - id: for_guardian
        applies_when: { audience: guardian }
        text: message.occurrence.provider_late_guardian_text
      - id: default
        text: message.occurrence.provider_late
```

A blueprint timer's `notify` step names `channel`, `template`, `purpose`, optional `fallback: guardian`, and a
`payload` mapping each template variable to a record field; an automation's may also name a field of a parent of its
record (`starts_at: session.starts_at`), through a single `read: kernel` relation, never an internal field. Publish-time validation refuses: undeclared channels,
purposes or templates; a placeholder that is not a variable; a payload missing or adding a variable, naming an unknown
or nullable field, or of the wrong type; a template key that spells a target value (`..._remote`, `config.target_in_name`); not exactly one default variant;
`applies_when` dimensions or values outside the closed vocabulary (`targets.yaml`, `config.unknown_target`, the same
vocabulary as config and UI, ADR 011); two equally specific variants one message could match
(`config.ambiguous_target`). The most specific matching variant wins, whatever the order. The audience is how the
message reached its Party (`recipient` or `guardian`, which exclude each other), set by the dispatcher; an intent
that carries one is refused, and a role in a message variant is refused at load (it would never match).

A provider that writes emails from its own templates (HubSpot) gets the one the agency named for the message
(`email.provider_templates`); without one the message is refused (`email.no_template`). `GET /v1/settings/connections` says which emails of the
agency have none yet (`templates`), those nobody can switch off first, also before the provider is chosen. Bindings per
environment (GM5) are not built.

## Quiet hours and rate limits

Per tenant config: `messaging.quiet_hours_start` / `_end` (`HH:MM` in `tenant.time_zone`, may span midnight, equal
values = none; type `time_of_day`, checked at write), `messaging.quiet_hours_channels` (default `sms`, `email`, so in-app is not held), and
`messaging.rate_limit_per_hour` per reached recipient and channel (0 = no limit), counting sent rows and rows being sent by any dispatcher.
`tenant.time_zone` has type `time_zone`: an unknown zone is refused at write with `config.unknown_time_zone`, and a
zone that still does not parse stops the tenant's round instead of turning into UTC. Quiet-hour ends in a DST gap
move to the first valid instant; in a repeated hour, to the first of the two. A held row keeps its key and is sent
when the window ends, with reason `messaging.quiet_hours` or `messaging.rate_limited` recorded meanwhile.

**An agency's paid month.** `sms.monthly_max` (platform value, an agency may only lower it) is the most SMS one agency
sends in a calendar month. The month is UTC's for every agency: one on the agency's own clock would start again when the
agency changes its time zone. Reserve counts under a lock per agency, in the transaction that lets the message go, and
reads the limit and the clock there: two dispatchers never pass it together, nor does a batch that started before the
limit was lowered or the month ended. What may have been paid counts: sent, being sent, not known yet, and given up
while not known; a captured message does not. A sign-up code, which leaves outside the outbox, is counted
(`signup_codes.left_at`) and refused the same way. Past the limit a message is `refused` with `messaging.monthly_limit`, not
kept for the next month, as a late reminder is wrong. One message counts once, whatever its length: the parts a
provider bills are bounded by the channel's longest text (`sms.text_max`), which an agency can only shorten.

## The generic lease core (`kernel/src/lease.rs`)

Claim, touch, release, retry backoff, the attempt cap and the lease guard are not messaging code.
`LeasedTable::new(table, ready_state, leased_state)` builds the claim, touch and release statements for any kernel
tenant table with `id, state, attempts, next_at, lease_owner, lease_until, reason`; one table can carry several
queues. `Kernel::lease_claim` (with the attempt cap), `lease_touch` / `lease_touch_in` (guarded extension before
each effect, and the heartbeat of a long job), `lease_release` (retry, deferral that gives the attempt back, dead
letter, refusal, any other state) and `lease_write` (a guarded completion statement) run them. Lease times are the
database's `now()`; `next_at` is business time (the tenant clock), so time travel in tests still moves due dates.
The outbox is `LeasedTable::new("deliveries", "pending", "sending")` plus `("deliveries", "unknown", "checking")`
for reconciliation; its own statements are the `sent` mark, the route stamp and the rate check.

**Durable jobs** (ADR 008, [automations.md](automations.md)) are a second user of the core:
`LeasedTable::new("jobs", "pending", "running")`. `lease_release_in` (a release in the caller's transaction) serves
both: the dispatcher's rate-limit deferral under the recipient's lock (C29) and a job's completion with its
effects. Automations send through the same outbox: their message steps are flow `automation.<id>`, step
`v<version>.<notify id>`, keyed by the job key.

## Sign-ups and their meetings (f-messages-onboarding)

| When | Message | Channel | To |
|---|---|---|---|
| a place is booked | `info_booked`, `welcome_booked` | email | whoever booked it |
| `reminder.signup_first_minutes` before the start | `info_reminder_day`, `welcome_reminder_day` | email | whoever booked a place still held |
| `reminder.signup_second_minutes` before the start | `info_reminder_hour`, `welcome_reminder_hour` | in the app | the same |
| `reminder.signup_missed_minutes` after the end | `info_missed`, `welcome_missed` | email | whoever booked for someone marked absent |
| the meeting is moved | `info_moved`, `welcome_moved` | email | whoever booked a place still held |
| the meeting is cancelled | `info_cancelled`, `welcome_cancelled` | email | whoever booked a place still held |
| the meeting's step is done | `info_attended` | email | the person |
| the rules are accepted | `step_completed` | email | the person |
| the team validates the file | `completed` (tutor), `completed_family` | email | the person |

Each is one entry of `messaging.off`, `messaging.channels` and `messaging.texts`, like any other message. A place that
staff gave has no booker and sends nothing. An absence marked after the delay sends nothing.

## Three more messages, all in the app (f-notifications-all)

| When | Who is told | Not told |
|---|---|---|
| A background check waits for a decision: sent, sent again after a refusal, renewed, sent after its period ran out, or moved to another site | the coordinators and remote coordinators of its site; a move, once each | its own author; nobody for a correction while it waits, nor once it is decided, nor when staff take a decision back; managers, who may decide too |
| A tutorial by video ended without its pupil | its tutor, the only one of its people who can answer, asked whether it took place | once they or staff have answered |
| Someone is put on a single session at a school, to help | that person, without its title or hours: not everyone with a place on a session may read it | whoever put themself on it; nobody for a pupil, a meeting, a session by video or one of a series |

A family is not asked whether a session took place: it has no way to answer. Nobody is told of a series they are put on. A message held by the hourly limit
can come after the session it asks about was answered for, or the session it announces was cancelled; a check sent and
moved within seconds tells the new site twice.

## A tutor who cancels too often

For an active remote pair: its tutor cancelled `occurrence.provider_cancel_row` of its sessions in a row (2; those still
to come included), or `occurrence.provider_cancel_count` of the last `occurrence.provider_cancel_last` whose time has come
(3 of 8). Each agency sets the three numbers; 0 never tells. A session anybody else cancelled is passed over, staff who
act for the tutor and another tutor who gives one of its sessions included (read from the session's history, archived
or not); one that took place, or still stands, ends the run. Once each
time ([automations.md](automations.md), "N in a row, or N of the last M"); when both are reached, the second is told.

| Who is told | How | An agency changes it |
|---|---|---|
| the tutor | in the app and by email | `messaging.off`, `messaging.channels`, `messaging.texts` |
| whoever follows the pair (its referent), unless they are its tutor | the same, naming the pair and no session | the same |
| the coordinators of its site | in the app and by email, once the agency asks | `messaging.channels` |

A pair at a school keeps `automation.pair_cancels_often`: every cancelled session of the pair, over days, whoever cancelled
it. Since version 2 it leaves remote pairs out, so that a tutor is not told twice of one thing. What is lost by it: the
sessions of a remote pair that the family or staff cancel no longer set an alert off.

## Texts no step sends

Every other text of the pack is sent by an automation. A test compares this table with the pack, both ways.

| Text | Waits for |
|---|---|
| `message.identity.code` | sent by the kernel, not by a step: the code of an e-mail or SMS sign-in |
| `message.account.activation` | accounts: activation and password links |
| `message.account.verification_code` | accounts: activation and password links |
| `message.account.contact_code` | accounts: checking an address |
| `message.account.phone_code` | accounts: checking a phone number |
| `message.account.password_code` | accounts: activation and password links |
| `message.account.password_link` | accounts: activation and password links |
| `message.account.email_change` | accounts: changing an address |
| `message.account.access_code` | accounts: sign-in codes of a family |
| `message.account.access_code_child` | accounts: sign-in codes of a family |
| `message.site.assignment_refused` | the refusal of a site someone asked for, which does not exist yet |
| `message.occurrence.added` | `message.occurrence.scheduled` is sent in its place |
| `message.occurrence.waiting_for_you` | `message.occurrence.join_now` is sent in its place |
| `message.occurrence.beneficiary_late` | `message.occurrence.pupil_missing` is sent in its place |
| `message.pair.ended` | `message.engagement.ended` is sent in its place |
| `message.pair.cancellations_row` | `message.occurrence.cancelled_often` is sent in its place |
| `message.pair.cancellations_often` | `message.occurrence.cancelled_often` is sent in its place |
| `message.pair.cancellations_staff` | `message.occurrence.cancelled_often_staff` is sent in its place |
| `message.report.due` | `message.report.write_now` is sent in its place |

## Before a session (tutoring pack, `session_reminder_*`)

| Session | To | First | Second |
|---|---|---|---|
| on site | its tutors | the day before, `reminder_day` | an hour before, `reminder_site_second` |
| on site, a joint session too | the volunteers on civic service of its roster | the day before, `reminder_volunteers_first` | an hour before, `reminder_volunteers_second` |
| by video | its tutor | an hour before, `reminder_hour` | half an hour before, `reminder_half_hour` |
| by video | the family | an hour before, `reminder_family_first` | half an hour before, `reminder_family_second` |

All by email. The pack gives the times above; an agency moves each one from 5 minutes to 14 days before
(`automations.timing`), turns it off (`automations.off`), and sets each message's channel and text like any other. The
reminders already waiting follow; a session planned before a release that adds a reminder gets it only once it is moved.

A reminder that runs later than its hour goes only within 2 hours (the day before), 30 minutes (an hour before, on site)
or 15 minutes (by video): one of a session planned late, of a time moved into the past, or after a stop or a pause of the
automations. Quiet hours hold an email that is on time: for a session early in the morning both reminders of a night
arrive together when it ends, and one whose session has begun by then is not sent.

A volunteer on the roster as a tutor is reminded as a tutor alone. The session's own tutor who is a
guardian of the pupil is reminded as its tutor; a second tutor on the roster who is one gets both reminders. A substitute is not reminded, the session's own tutor
is. The pupil's own reminder in the app the day before (`session_reminder`) has a fixed time. Whoever
turned the session reminders off for themselves (`notification_setting.session_reminders`) gets none of these.

## Adding a channel adapter

1. Implement `kernel_api::Channels` in an adapter crate: return a fixed `mode()` and `format()` (`Plain` for SMS
   and push, `Html` for HTML email); refuse an empty idempotency key (`messaging.idempotency_key_missing`); pass the
   key to the provider so a repeated key has one effect and returns the same receipt; in `live` mode refuse any
   `Message` whose `environment` is not production; map outages before the request to `PortError::Unavailable`
   (retried), a timeout or broken connection after the request to `Unavailable` with
   `kernel_api::messaging::RESULT_UNKNOWN` (reconciled, not retried), and permanent refusals to
   `PortError::Refused` (dead letter). An adapter over HTTP sends with `adapter_channels::http`, which holds the time
   limits and what a missing answer means. Implement `lookup` if the provider can tell whether it has a key. Fill
   template text only with `Channels::render` (the default escapes user values for the format; an override must
   do at least as much).
2. Add it to `CHECKED` in `crates/adapter-channels/src/tests.rs` and run `adapter_channels::conformance::check` on
   it. `every_adapter_runs_the_conformance_suite` fails when an `impl Channels for` anywhere is missing from that list.
3. Declare the channel in the pack's `messaging.yaml`, wire the adapter with `Dispatcher::with_adapter(channel, ..)`
   in `server`, and add any provider settings as declared config keys (ADR 024).
4. Do not read identity fields; resolution is the kernel's job.

## Placements

Kernel tables (the outbox and contact points among them) live in every placement. `kernel_create_tenant_schema` is
idempotent and also upgrades an existing own schema: missing tables, missing named indexes, and CHECK constraints
made equal to public. `migrations/9999_placement_schemas.sql` runs it for every placement schema after the other
migrations, on every deploy, so a tenant moved before a migration gets what it adds
(`migrations_upgrade_own_schema_placements`). New migrations take numbers below 9999 and are added to the one list
`kernel::testkit::MIGRATIONS` (`migration_list_is_the_folder` checks it against the folder). A runner that tracks
applied versions must treat 9999 as repeatable and run it after every deploy. Own schemas created before
this change keep their old unnamed indexes next to the new named ones (redundant, harmless).

## Open points

- Staging has no test API; a staging tenant reaches a sandbox adapter only for allow-listed recipients.
- Contact points have no command yet (tests seed them through `testkit`); a quiet-hours hold has no
  expiry but the `until` of its step; the
  synthetic flag (GM9) is not built; provider delivery events (GM3 second half) are not built.
- Rows in `unknown`/`checking` do not count towards the hourly limit (they may or may not have arrived).
- Messages carry template keys, variants and params; the gate of a channel renders the text (`Channels::render`).

## Emails for what is given by video (tutoring pack, `*_email`)

Beside the messages in the app, which stay as they are. Each is a file of `messaging.d`, with a text for each reader.

| When | Family | Tutor | Staff |
|---|---|---|---|
| a single session is planned | `planned_family` | `planned_provider` | |
| a series is planned, once for the series | `series.planned_family` | `series.planned_provider` | |
| a session is moved, but whoever moved it | `moved_family` | `moved_provider` | |
| the pupil was absent | `missed_family` | | the site's coordinators, `missed_staff` |
| the tutor was absent | | `missed_by_provider` | the same |
| both were absent | `missed_both_family` | `missed_both_provider` | the same |
| a new pair, begun a week ago at most | `pair.matched_family` | `pair.matched_provider` | its referent, `pair.matched_staff` |
| a pair is ended | `pair.ended_family` | `pair.ended_provider` | its referent, `pair.ended_staff` |

The family is the pupil's guardians, or the pupil who has none; a tutor who is a guardian gets the tutor's text alone. The
referent of a pair does not see its sessions, so is written to about the pair only, and not when it is their own doing.

Missed is said only of a session that was under way: past sessions an agency loads tell nobody that they missed one.
Their tutor is still asked for what is missing, by email as in the app: the report, and whether a session without its
pupil took place. If the platform's
worker was down for a whole session, that one is told in the app only.

An agency turns each message off with `messaging.off`. They count in the hourly limit
(`messaging.rate_limit_per_hour`, 6 for each person and channel): someone planned for many single sessions within an hour
gets the rest later, a cancellation behind them too. The texts give no reason for an end, no link and no address to reply to.

## Emails for what is given at a school (tutoring pack, `*_site_email`)

The family has the messages in the app and by SMS it had; these are for whoever goes to the school. Whoever moved or
cancelled a session is left out, not a tutor who plans their own; what is past is not announced.

| When | Tutor | Volunteers on civic service, of its roster |
|---|---|---|
| a single session is planned | `planned_provider_site` | |
| a series is planned, once for the series | `series.planned_provider_site` | |
| somebody is put on a single session | | `joined_roster_email`, whoever they are; it does not name the session |
| a session is moved | `moved_provider_site` | `moved_volunteer` |
| a session is cancelled, but by the end of its pair | `cancelled_provider_site` | `cancelled_volunteer_email` |

The tutor also has by email what the app asks of them: to write a report (`message.report.write_now_email`) and to say
whether a remote session without its pupil took place (`confirm_attendance_email`). In a joint session the tutor hears of each session it is made of, a volunteer of the joint one. The daily report's
`message.report.daily_email` goes to whoever `daily_report.told` lists.

## What an agency may add (tutoring pack)

The coordinators of a meeting's site may have a copy of the reminders its guests get: `message.onboarding.staff_reminder_first`
and `message.onboarding.staff_reminder_second`, by email or in the app. Both are offered, so nothing goes out until the agency asks:
`"message.onboarding.staff_reminder_first": { "email": "email" }` in `messaging.channels`. Offered the same way:
`message.onboarding.staff_booked` (somebody has booked; it does not say who), `message.report.staff_reminder_first` and
`_second` (a report of which nobody has handed in a section: with two tutors, none once the first of them has) and, for the referent of a session's pair,
`message.occurrence.moved_copy` and `message.occurrence.cancelled_copy`. A referent has these only of sessions they may
see, as a coordinator of the site does. An SMS or a push beside any message is asked for there too:
`"message.onboarding.info_reminder_hour": { "in_app": ["in_app", "sms"] }`.

## One message in one file (`messaging.d`)

`packs/<pack>/messaging.d/<id>.yaml` holds a message whole: its rule, its people, its channels, its words in each
language. The loader (`manifest::entries`) writes it out as the automation, templates and labels described above, so
every check and every rule of sending is theirs. Its lock is beside it (`<id>.lock`): a new message changes no file that
another branch changes.

```yaml
format: message/1
id: pair_matched                     # the file's name, and the automation's
version: 1
name: { en: "A pair is made", fr: "Un binôme est formé" }
run_as: reminders
trigger: { record_created: { entity: engagement } }
rule: { when: "record.status == 'active'" }   # any other field of an automation
each:                                # fields every message below has, unless its `step` says otherwise
  purpose: session_updates
  names: { pupil_name: beneficiary_label, tutor_name: provider_label }
send:
  - id: tell
    to: [family_in_app, tutor]       # by name: `audiences` in messaging.yaml, per record
    channels: [in_app]
    text: { en: "{pupil_name} and {tutor_name} will work together.", fr: "..." }
  - id: tell_family
    to: [family]                     # `family_of`: outside the app a pupil is reached through their guardians
    offered: [email]                 # off until an agency asks
    text: { en: "{pupil_name} has a tutor: {tutor_name}.", fr: "..." }
    step: { while_in: [active] }     # any other field of a step
```

- A message takes from `each` only the variables its words use; their types are the fields'. `template` gives another key
  than `message.<id>.<send id>`; without `text` it names a template declared elsewhere, in any file (the same words on another step).
- Refused: an audience nobody declared or uses, a contact channel (email, sms) that would reach someone beside their
  guardians, a variable nothing gives, a message on no channel.
- A changed rule is a new version: the old file becomes `<id>.v<version>.yaml`, without `name` and `text`, until its
  jobs have run.
