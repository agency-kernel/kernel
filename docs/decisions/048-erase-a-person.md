# 048. Erasing a person: the row stays, nothing in it says who

- **Status:** proposed
- **Date:** 2026-12-26

## Context

A person asks for their account to be deleted, or staff erase someone who asked them to. Nothing can do that today:
archiving closes the access and keeps everything (ADR 041 left the erase to a row of its own). After an erase no page,
export, file or search returns the person, while counts, hours and the records an agency must keep stay true. Another
agency that knows the same person is not touched.

A read of the whole schema (26 December) shows why this needs a decision and not a `DELETE`:

- A person has two ids: the record of the person, and the actor that memberships, sessions, reports and most kernel
  tables use. Several records can share one actor.
- Some 35 pack entities and 15 kernel tables tell something about a person. No foreign key joins them, so a deleted row
  leaves ids that point nowhere, and hours that add up to something else.
- Names are required, some lists of editable fields are closed, some states are read-only: the normal write path would
  refuse the blanking, or send messages about it.
- Copies sit outside any blueprint: rows of an import in `jobs.spec`, whole records in `command_replays.result`,
  parameters of messages, reasons typed into a command and kept in the trail, and the old and new values a change of a
  person leaves there (`trail.changes`, ADR 018).
- Nothing marks a field as personal. `internal` is a rule for readers and leaves names out.

## Decision

1. **Erasing is emptying, in place.** The rows stay, with their ids, dates, amounts and closed choices. Every value that
   says who the person is, or tells of them in words, goes. The ids stay in other rows and lead to a record that names
   nobody. There is no undo.
2. **The pack says what goes, for each entity, and the loader refuses silence.** A blueprint has an `erase:` block: for
   each way a row belongs to someone (`of`), the fields that hold the person (`by`) and the fields that go (`clear`).
   A field in `by` may hold the id of the person's record or their actor: the queue looks for both, so a pack need not
   say which. It can also be a field of a record this one references (`{ through: engagement_id, field:
   provider_id }`), or the issuer and subject of a login. Every other field, whatever its type, is listed under `stays`,
   also in an entity that belongs to nobody; only the id, the version and the lifecycle state need no word. A yes or no
   can be health data, and no type says "personal", so the loader does not guess: a field nobody decided about does not
   load. It does know which entities are people (their `by` holds `id`): a reference to one that no `by` names is
   refused, and so is a `by` that leads to something else. An actor's id has no `ref`, so the loader cannot ask about it.
   What goes depends on whose row it is. The report on a pupil empties when the pupil is erased. When its author is
   erased it stays: it is the pupil's file, and its author is then an id without a name. So do the notes of a pair, a
   lesson's board and the old ids of a pair and its sessions, which an import needs to know them again: they go with the
   pupil, not with the tutor. The title of a pair, a series or a session goes with either, because it usually names both;
   an event loses its title with its organiser too, and staff can type another.
   A field that may be empty becomes null, a required text an empty text, a required json its declared empty value. The
   loader refuses `clear` on a required field that has no empty value or is part of a unique index: two erased people
   would collide. Such a row, or one that is nothing but the person (a message in a chat, an invitation, an id in the
   old software), is `delete`d; when every way deletes, there is nothing to list under `stays`. 
   The record is the file of whoever's way takes all that the others take (the pupil, for a report); the loader refuses
   a block where nobody does. Only with that person go the fields a tenant added (ADR 038) and the words typed into the
   record's commands. A record that only names someone by id loses nothing, not even in the trail.
3. **The kernel's own tables have one list in code**, `kernel::erase::TABLES`: every table of the kernel has a line
   that says what happens to it, or that it holds nobody, and why. A test refuses any table without a line: it does not
   filter by kind of column, because a plain text can be an email.
   - Deleted: links to an account, sign-ins, contact points, devices, codes, preferences, popup marks, files, saved views. A
     view shared with a role is the agency's list: it stays, and its author is an id without a name.
   - Emptied: parameters and addresses of messages, typed text and `changes` in the trail. A message or a job still waiting is
     closed first, with the reason `record.forgotten`, and a message whose fate is unknown is not asked about again. One
     that a worker holds at that moment is waited for, and its record with it: a deleted record would leave no way to
     find it.
   - Replays hold whole records, also under the staff member who sent the command. They are deleted for everyone when
     their window ends, and at an erase by the record as well as by the actor.
   - A bulk job holds many people. When it ends, in any final state, the typed values of its items are emptied for
     everyone. Ids and results stay, so its status still reads and a repeat of its key gets the stored result.
   - `accounts` (issuer and subject of a login) is shared by all agencies. The row stays while another agency links it.
     When none does, it is deleted by a function of the database owner that takes only an account no link names, under
     a lock that a new link takes too, and answers nothing: an agency does not learn that another one knows the person.
     Not built, and not decided: it asks for a right to delete that the application does not have.
   - `assisted_requests`: the typed reason, of a request the person made or one about them, becomes the word `forgotten`. The
     owner agreed on 29 Dec 2026 to an UPDATE grant on that one column for it. A trigger refuses any other text, so the
     application cannot rewrite what somebody typed; the rest of the row stays as the proof of who looked.
   - `client_diagnostics` names nobody by design and goes after its own retention. An unquoted name in an error's words
     can stay until then; nothing says whose report it is, so an erase cannot find it.
   - The `people` of a popup (ADR 036) loses the id, in the draft and in the live document, unless it is the only one. In the trail of its
     publishes the id stays, and names nobody.
4. **The trail keeps what happened, not what was typed.** The entries stay, with action, time, states and the inputs of
   a closed type. Typed text and the digests of files go from every entry about a record the erase emptied or deleted.
   So does the whole of `changes` (ADR 018), whatever the type of the field: an old birth date, gender or choice is the
   person's own, and "inputs of a closed type" above speaks of what a command was given, not of these values.
   Of a record that is not the person's file and only loses some fields, the values of those fields go.
   The erase writes one entry of its own, at its end, on the request: that row says who asked, when, for which record
   and how many rows were emptied.
   `audit_log` is not emptied: the application cannot change it, by design. So it must hold no person of an agency. The
   words typed to ask for a look at what somebody sees are not in its `assisted.ask` rows (owner, 30 Dec 2026): who, about
   whom, when, how long and the request are, the words stay on the request, and the row says `forgotten` in their place,
   the older rows too since a migration. One thing still breaks it: the row of each page looked at (`assisted.read`)
   copies the same words beside the ids of both people, and an erase does not reach that copy. Whether it goes is the
   owner's to say. The log holds settings, the emails of operators, and today also the email of an agency's first administrator, in the row of
   its creation. Part 2 stops writing that email (the invitation holds it, and an erase deletes invitations), and a
   migration takes it out of the rows already written. A typed reason can still name someone. The console says only
   that it is kept: part 2 adds "do not name anyone" beside the field, in both languages.
5. **The person, not one record.** Several records can share an actor. A request covers them all, and all the person's
   memberships. Whoever asks needs the right on every one of them. Otherwise it is refused, without naming the others.
   A record without an actor is erased alone. Someone with
   memberships and no record is to be erased by their actor; no route does that yet, for each starts from a record.
6. **A request, a wait, then the work.** `erasures` has one row per request, with ids only. It is the proof afterwards.

   | State | Meaning |
   |---|---|
   | `waiting` | Until the due time nothing changes. The person gets a message at once (the automation of a pack, trigger `erase_asked`) and sees the date; staff see it too. Either can cancel, signed in as themself |
   | `held` | Staff with the right stopped it, with a reason. It waits until they let it go |
   | `running` | Can no longer be cancelled |
   | `keeping` | Only the fields of point 10 are left |
   | `blocked` | The CRM or the training platform has not accepted a removal for some days. Staff remove the person there and confirm it by hand |
   | `done`, `cancelled` | Final |

   A person has at most one open request (a unique index). Asking again answers that request, with its date unchanged,
   whoever asks; staff who ask while it waits do not shorten the wait.
   The person need not have a request to be held: a hold on a person makes a later request wait.
7. **The first transaction closes everything at once.** It waits for every write about the person that is still open and
   keeps new ones waiting (one advisory lock for each id they go by), locks the request (as cancelling does) and checks every
   refusal of point 9 again, the last administrator under the lock that ending a membership takes. If one applies, nothing
   changes: the request still waits and keeps the code of the reason, which staff see. A message a worker holds at that
   moment, or a database that fails, is no reason to tell: the step is tried again. A record asked for by its own id, and
   linked to an account since, is that person's now: the request moves to them, or is refused while they have one of their
   own, and any request while a record of theirs is held (`erase.asked_twice`). The other way round, the request and the
   stop keep every id the person went by when they were made (`known_as`; each stop, a repeated one too, adds the records
   the person has by then, and one linked later comes under it at the next stop): when a record of then leads to nobody or to
   somebody else, nothing starts (`erase.record_moved`), for it would stay whole behind a request that reads as done, and
   it is not taken along, for it may be another person's. Staff link it back, or call the request off and ask for each. A
   stop still counts for such a record. The right of whoever asked is asked again too, of the whole person, in the same
   transaction: with a role elsewhere since, a record that moved, or an asker who left, nothing starts
   (`erase.asked_beyond`). Someone who may then asks again: the request is theirs, its date stays. What a person asked for
   themself is all of them and needs no such look. Otherwise, together:
   - sign-ups and codes are found by the account and removed, then the link to the account goes;
   - memberships and delegations end, in both directions, and the id leaves the `children` of others
     and the `people` of a popup. A popup that names nobody is for everyone, so one that names only them keeps the id;
   - the person's records move to a closed state, which the pack names (`person_status.erase.to`), and so do their
     availability and capacity (`to:` in the `erase:` block), or a planner would still be offered them. An erase changes
     no other state. The CRM and the training platform see someone who left, and remove them (ADR 041, 044);
   - the request gets its start. No record carries a mark of its own: the request is what says a person is erased.
   From then on every write to such a record is refused (`record.forgotten`), whoever asks, and so are a new row that names
   the person, a login linked to them and a change to a field the erase empties elsewhere: a form opened before, an
   upload, an import, a job queued earlier, a reactivation. What names nobody may still change on a session or a report
   that is also somebody else's.
8. **Then the queue empties table after table**, in bounded steps that can be repeated, so a crash continues where it
   was. It writes through its own door: the kernel's own statements, scoped to the tenant, and not the update
   path, so no automation starts and no message leaves. Each emptied row gets a new `version`, and the door rewrites
   every stored label that copies a cleared field (`managed_by_label`); which ones, it reads from the entity's
   `read_model.labels`, so no pack lists them. No route, module or
   pack can call it. It is `done` when a last look over every table finds nothing left and the removals were accepted.
   The worker does it in its rounds: the row of the request is locked for each step, so two workers never empty one person
   together. Where a pass stands is not stored: a second one changes nothing, so another worker begins again. What has to
   wait is looked at again after a minute (a message on its way) or an hour (a refusal, a removal elsewhere, an error).
   The last look comes an hour after the start at the earliest: a device registered or a preference saved by a request let
   in just before the start does not ask the lock of point 7, and is found then. A table that refuses the emptying is an
   error the worker reports, not a refusal.
   Not built yet: the state `blocked`, and the owner's function of point 3 (`accounts`). Requests that ended before it
   exists left that row behind, so the function comes with a pass over the ended ones. The typed reasons need
   none: their word (point 3) came in the same landing as the first erase that can end.
9. **Who may ask.** For themself: whoever has a role in `people.erase_self_roles` (none by default), signed in as
   themself, never while acting for someone. For someone else: the action `erase` on the record, which a pack gives to
   its administrators only, within their reach. Staff cannot use it on themself, nor while acting for someone.
   The reach that counts is the one of the roles that may erase, over every role of the person, ended ones too.
   That an erase was asked, held or called off, and why, is read in the history only by who may erase the person: the
   person sees the date of their erase, never that it is on hold nor that it was refused when it was due, also when they are staff. A hold put on a record before it was
   linked to the account is shown with the request it keeps waiting, and is let go there. Nothing more is asked or held once it is done.
   The same goes for what told the person: the run in the history and the message among those staff read.
   Whose record gets an account after the request is told then. Calling off takes back what still waits to be sent; who
   was told already is not told that it was called off (not built).
   Two people cannot see or call off their own on that page: one whose record is archived, for they are let in nowhere;
   and one of an agency that published its own policies before `own-account` came with the pack, until it publishes again.
   Both ask staff.
   What would refuse the erase when it is due refuses the request at once: the closing is run and undone. Staff who hold
   a request type why; that goes from the trail with the rest when the person is erased.
   Refused, with the reason: a pair still open (as archiving is) or a session still to come, given or received; the last
   administrator; the only guardian of a child who is still active. A session counts whoever they are at it: who gives it, stands in, receives it or takes part. A guardian whose role
   has an end is about to leave too, so they do not count; a child counts by a role or by an open record.
   The first two are the pack's: the record rules asked when the status is set, and `person_status.erase.to_come`. They
   are asked whatever the record holds, so one already archived is judged the same, and of someone who has a role and no
   record; the other rules are not, or an old record with a wrong postal code could never go. A child's own record is a request of its own.
   Archiving someone is refused alike, by `person_status.open`: a session under way, or planned and not over, whoever
   they are at it. It is asked of every write that leaves the record archived, a create too, and of whoever the record
   named before it. A record already archived is asked only when it is linked to someone.
10. **How long some things stay.** A `clear` can name a setting in days (`after: people.keep_report_days`). Those fields
    are emptied that long after the due time. Meanwhile only whoever may erase reads them. Each setting has a minimum
    and a maximum and defaults to 0: what the law of a country asks to keep is the agency's own decision, not one the
    product makes silently.
11. **A deleted person is shown as one.** Where a name would stand, the server gives a label in the reader's language
    ("Deleted person"). Lists, searches and pickers leave the record out.

## Settings

| Key | Default | Bounds | Who |
|---|---|---|---|
| `people.erase_self_roles` | none | roles of the pack | tenant |
| `people.erase_wait_days` | 14 | 1 to 30 | platform, tenant |
| `people.erase_reason_max` | 500 | 50 to 5000 | platform, tenant |
| `people.keep_*_days`, one per kind a pack names | 0 | 0 to 3650 | platform, tenant |

## How it is proven

One test plants a word of its own in every text and json column of every table that can hold someone (from the
catalogue, not from a list in the test), for two people of one agency and the same person in a second one. It erases
one, then searches the whole database: the word is nowhere, the others' words are all still there. The same test asks
each list, export, search and file route, and runs in a tenant with a schema of its own too. Mutations: a `clear` left
out, the tenant left out, a step skipped after a crash, a write after the start, a refusal not checked again when
due, a copied label left as it was, a kept field emptied early.

## Consequences

- **Words others wrote** are emptied where the row is about the person. A name typed into a text about someone else, or
  into the title of a group session, cannot be found by a rule. The screen says so to staff before they confirm.
- **A colleague's copy** of the name in the stored answer of a command, about a colleague's own record, goes when that
  answer's window ends, as for everyone. An erase does not find it earlier.
- **Contacts of a school or a partner** are text about an organisation, with no person behind them: a name, a job, an
  email, a phone. Someone who is a pupil or a volunteer and also such a contact is not found there by an erase. The
  screen names these places to staff before they confirm, and whoever edits the school or the partner removes them.
- **Lists of people inside one field** (`children` of a membership, the roster of a series, who raised a hand on a
  board and who drew) cannot be a `by`. The ids in them stay, as everywhere, and name nobody; point 7 takes them out of
  `children`. What someone drew on a group's board goes with the board's pupil only.
- **Backups** hold the person until they expire, and ADR 027 sets no expiry today: it needs one before a real agency
  opens. `erasures` is in the same database, so an older backup does not know of a later erase. Finished erasures (ids
  and time, no name) are therefore also written outside the database, and a restore runs that list again before the
  agency opens. That file is built with the backups. Until then, a restore can bring an erased person back.
- **The login** at the identity provider may serve another agency. The erase removes our link and nothing there.
  Deleting a login that no agency uses any more is a call to the provider, and a step of its own.
- **An import** can bring the person back. That is a new person.
- **Retention** (k-record-retention) uses the same door and the same queue: "older than" instead of "belongs to".
- Built in parts: (1) the `erase:` block, the loader's rule and the pack; (2) replays, bulk jobs and the audit log no
  longer keep people; (3) the request, the queue and the proof, for staff; (4) one's own request, and the screens. The
  periods of point 10 come with k-record-retention, which needs the same step.

## Rejected

- **Deleting the rows.** Hours, counts and the other person's history would change after the fact.
- **One shared "deleted person" id.** Several rows are unique per person, and two erased people would become one.
- **A list of personal fields in code.** It is right on the day it is written. The loader's rule stays right.
- **Encrypting each person with a key of their own and throwing the key away.** It would also reach the backups. But
  search, sorting and filters on names would need another design. It can come later, under this same request.
- **Erasing at once, or a wait of 0 days.** One wrong click by staff, or one stolen session, could not be taken back.
- **Leaving out the hold.** Someone under investigation could erase the proof by asking for it.

## Open for the owner

1. Is 14 days a good wait, and is it right that no role can delete itself until an agency says so?
2. Which records must French agencies keep, and how long? Until we know, every period is 0 and the agency decides.
3. How long may a backup live?
