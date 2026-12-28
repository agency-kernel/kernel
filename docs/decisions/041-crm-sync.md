# 041. Sync to an outside CRM: one way, chosen fields only, a removal that is never lost

- **Status:** proposed
- **Date:** 2026-12-23

## Context

An agency that keeps its contacts in a CRM wants the people it registers here to appear there. Those people include
minors, and some fields tell of health or special needs. What leaves is the agency's choice, but the default has to be
the least, and a person who leaves the agency has to leave the CRM too. Two parts: (a) this branch, the port, the gate,
the settings and a simulator; (b) the queue, the nightly run and the removals.

## Decision

1. **One way.** People go out; nothing comes back into the product. The port is `kernel_api::crm::Crm`: `put(person)`
   and `remove(key)`, both safe to repeat.
2. **A key that names no one.** The CRM knows a person by a random id made for this sync, never the record's id.
3. **A closed list in the pack.** `packs/<pack>/crm.yaml` lists the fields of one entity that may leave, each stating
   whether it is sensitive. The list is not the blueprint's `internal` mark: some fields that tell of a pupil's
   support are deliberately not internal. Ids, references, files and free json cannot be listed; free text about a
   person (notes) is left out by the pack.
   A pack without the file lets nothing leave.
4. **The agency chooses, from the least.** `crm.sync` (off), `crm.fields` (names only), `crm.sensitive_fields`
   (none), `crm.names` (`field=name`, the CRM's own name), `crm.people` (kinds, none), `crm.sync_at` (02:00, in the
   agency's time zone) and `crm.remove_when_off` (off). A sensitive field in `crm.fields` is an unknown choice.
5. **The server asks for the confirmation.** A registry key can be declared `confirm: true`: a tenant list, empty by
   default, that no platform or pack value can fill. A value it does not hold yet is refused
   (`settings.confirm_needed`, naming the values) unless the same request names it under `confirmed`. The check sits
   in the one function every writer of a tenant value uses, so a draft, a publish, a restore and a platform admin
   creating the agency, which confirm nothing, cannot add one either. Removing a value needs nothing; adding it again
   is confirmed again. The trail entry of the change holds the confirmed values and who sent them.
6. **One gate.** `adapter-crm` holds the only way to a CRM. A person leaves only while the sync is on and the `crm`
   connection is proven (ADR 037), with the chosen fields only. Two fields under one name are refused. A field the
   agency stopped sending is emptied in the CRM at the person's next update, from the names sent last time.
7. **A removal is kept until the CRM accepts it.** It goes out when a person leaves the synced set: archived, of a
   kind no longer synced, the record gone, or the sync switched off when the agency asks for removal then
   (`crm.remove_when_off`). `crm_people` has one row per person the CRM has; the row goes only when the CRM accepted
   the removal. Every night each row is due again and the person is read afresh, whatever became of earlier tries, so
   nothing has to remember a removal and none is lost to a lost connection or a switch. `remove` needs the connection,
   not the switch. A removal goes out in the next nightly round, not at once.
8. **No value in a log or an error.** The gate answers a declared code, never the CRM's words. `CrmPerson` prints its
   key and a count. `crm_people` keeps the names sent and a hash, never a value.
9. **Once a night, only what changed.** The first worker after `crm.sync_at` plans the agency's day (`crm_runs`, one row
   a day). A person whose values, account and mapping are unchanged is not sent again. The names are noted before a
   call: if its answer is lost, a field that may have arrived is still emptied later. The gate sends only noted names: a
   field chosen in between waits for the next try. With no field left everyone is emptied, and
   stays a person to remove. A failed person is tried again
   with the automations' backoff, then the next night.

**There is no command today that erases a person.** The product archives. A real erase (records, sessions, reports,
files, retention periods) is ADR 048, not built yet. It closes the record and empties it, so the person has left and
point 7 sends the removal.

## Consequences

- When an agency moves to another CRM account, everyone is sent to the new one. The old account is out of reach from
  then on: the agency empties it itself.
- The console's Settings page asks for a yes per new value (`confirm` in `GET /v1/settings/explain`) and saves such a
  setting at once with `PUT /v1/settings`, not with the draft; a change to that setting waiting in the draft is taken
  out, as it would undo what was confirmed. The server holds the rule without the page.
- A version with a sensitive field that is no longer set cannot be restored in one step: the admin first confirms
  the field in the settings. This is on purpose: a restore must not send health data again unnoticed.
- After `email` is renamed to `Email`, an update holds both: the new name with the value, the old one to empty. A
  `Service` whose CRM ignores case drops the old one, or it would empty the value just set.
- A real CRM is one more `Service` and its declaration. It says "tested on a simulator" until a real run, and passes
  the suite the simulator passes (`adapter_crm::conformance`).
- HubSpot (c-crm-hubspot) finds a contact by our key alone, in a property the agency makes under a fixed name: were
  the name a setting, a change of it would hide everyone already sent, and their removals would look done. Before the
  first real run, find out what HubSpot answers when that property is deleted: it must not read as "no such contact".
- HubSpot refuses a person whole for one name it does not know. A misspelt name stays among the names to empty, so an
  old name HubSpot does not have is left out, and the person is sent. The names it has are asked once for all old
  names; without an answer the person waits, and is not refused. A contact the agency
  already has with the same email is not taken over: that person is refused until the agency decides by hand.

## Rejected

- **The console alone asks.** Any other client would skip it.
- **A flag "I confirm" without the names.** It would also cover a field the admin did not notice.
- **Two-way sync.** Two writers of a minor's record, with no rule for which one is right.
- **The record's id as key.** It would tie the CRM's records to ours for anyone who sees both.
