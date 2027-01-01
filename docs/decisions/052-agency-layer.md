# 052. An agency's own behaviour without a release: one layer per table, draft, preview, publish

- **Status:** proposed
- **Date:** 2026-12-29

## Context

The server runs one pack, built into the kernel. Every message, right, rule or state an agency wants, even one that is
pure YAML, is a kernel branch, a review and a release, and it then becomes the default for every agency. From 15 to
29 Dec, 164 of the 327 merges on main (its first-parent commits) touched `packs/tutoring/`, and only 1 of those 164
touched no `.rs` file.

Some of an agency's behaviour is already its own, each piece built on its own path:
- config values, with a draft, publish, history and restore (ADR 011, ADR 029 decision 6);
- screens and texts in one overlay document (ADR 030);
- filters (ADR 039), form rules (ADR 033) and fields (ADR 038);
- turning a message off, its timing inside the pack's ranges (ADR 008, amendment of 22 Dec), its channels and its
  words (`messaging.off`, `automations.timing`, `messaging.channels`, `messaging.texts`);
- access rules, proposed as an overlay (ADR 004, proposal of 24 Dec).

What is still missing is the rule itself: when a message goes, under which condition, to whom, and a message the pack
does not have. This record decides one way to make such tables an agency's own. Messages are the first table; the
others (rights, switchable rules, defaults) follow it without a new mechanism.

## Decision

1. **A layer is the pack's table plus the agency's difference.** The pack declares a table's entries, as today. An
   agency's layer for that table is a list of changes to entries named by their immutable ids (ADR 011): change a
   field the table opens, turn an entry off, or add an entry as a copy of a pack entry under a new id `agency.<id>`.
   What a request, a job or a page uses is the pack's table with the layer applied. The pack never holds an agency's
   difference, and a layer never holds a copy of the pack's table, so a pack upgrade reaches every agency.
2. **Each table declares what an agency may change, and what it may never change.** The declaration is in the
   manifest beside the table's type, and is checked at load. Nothing declared means nothing changeable. These are
   never open, in any table: the separation between agencies, the principal a flow runs as and its rights, an access
   limit, a secret, the audit trail, a platform bound or ceiling, and a write to a record (an agency's message
   notifies; it never runs a command). For messages also: a person's opt-out, the guardian fallback, quiet hours and
   the message limits. An opt-out is kept per channel and purpose (`messaging/recipients.rs`), so a copy keeps its
   source's `purpose` and is never `required`: a copy under another purpose would reach people who said no. A wall is
   never an option, whether or not a table declares it.
3. **Messages first.** An entry is an automation or a blueprint timer whose actions only notify. An agency may:
   - turn it off, and move its timing inside the declared range (the existing keys, read through the layer);
   - change its condition, only where the entry opens it: CEL over the same record and the same variables, checked
     at publish by the loader's own check (types, names, a fixed size). A condition names only the fields its entry
     lists: it reads as the flow does, so a field the admin may not read would be told by who gets the message. The first message entries (factory 1) open
     no condition: it is part of what makes a message correct, so it stays the pack's until an entry declares it and
     that is reviewed;
   - choose its recipients among the sets the pack declares for it (`RecipientSet`), never an address the record does
     not hold;
   - change its channels and words (the existing keys);
   - add a message as a copy of a pack message, with the same trigger kind and template variables, a condition,
     recipients and timing inside the same bounds, up to a number of copies a config key limits (declared min and max).

   The pack's side of the table is one file per message in `messaging.d/` (factory 1, agreed with the messages lane
   on 29 Dec): the message's rule, its template and its texts (`text: { en, fr }`) in one entry, expanded by the
   loader into today's automation, template and labels. A key that also exists in an older shared file is refused,
   so no message is declared twice while the shared files drain.
4. **Draft, preview, publish, history, restore: the settings' path, once for every table.** One draft per agency and
   table. Saving checks the format. Publishing locks the table's version row, compares the draft's version (a stale
   draft is refused, never merged), applies the layer to the current pack and runs the loader's validation on the
   result (the same checks as a pack, plus the table's declared bounds), then writes the new version, the snapshot,
   who and why, and the trail. Restore publishes an old snapshot as a new version: history is never rewritten. A
   reason is typed for a restore and for a change the table marks as high-risk. Where a table's fields are tenant
   settings (the messages table's, decision 8), this is the settings' own draft and publish, with the layer's
   document in the same draft and the same version, so one publish moves both. `PATCH /v1/settings` (ADR 029)
   changes those same keys live, without a draft: it runs the layer's checks too, so no value the publish refuses
   goes in that way.
5. **Preview runs the draft without its effects.** For a record the caller can read, the preview answers which
   messages the draft would send, when, to whom (by role, never an address the caller may not see) and in which
   words, beside what the live version sends. It reads under the caller's own view, inside their tenant, and sends
   nothing.
6. **A publish takes effect for that agency only, at once.** The effective table is cached by agency and version,
   and a publish moves the version in the same transaction as the layer. Pending jobs of a changed entry are planned
   again in that transaction, as a timing change is today (ADR 008, amendment of 22 Dec, decision 3). A job still
   runs the entry's version it was planned with, and the trail names the layer's version too. Another agency's
   table, cache and jobs are not touched.
7. **A pack upgrade reports, never fails.** A change that names an id the new pack no longer has, or that a narrower
   bound no longer allows, is reported on the agency's page and ignored until it is fixed, as a stale screen id is
   (ADR 030 decision 7). The pack's entry then applies. A copy whose source entry is gone, or narrowed so that the
   copy no longer fits, stops (it sends nothing) and is reported the same way. The upgrade dry run
   (`pack_upgrade.rs`) reads the layer's document too, so an operator sees these findings before the upgrade, not
   only the agency after it.
8. **Walls (tier 1).** Layers are stored per tenant under forced row-level security and read through the tenant's
   transaction only. Writes need Cedar `edit` on the table and a tenant-wide admin, checked first, so a refused
   caller learns nothing. The existing keys (`messaging.off`, `messaging.channels`, `messaging.texts`,
   `automations.off`, `automations.timing`, and the coming `messaging.copies`) are the first fields of the messages
   table: the layer sits on top of these tenant settings, keyed by message key, and reads and writes them as they
   are. A `messaging.channels` value may be a list (several channels per message). So the first table needs no
   migration and keeps the settings' draft, publish, history and restore; a field with no setting of its own (a
   condition, a copy's recipients) is stored in the layer's own document.

## Proof

Two test agencies on one server. Agency A publishes a change to a message rule (a channel turned on, then a copy of
the message to a second audience the entry declares) through the routes, without a restart or a release. A record event in A follows
the new rule; the same event in B follows the pack's. A restore brings A back. A change that widens a wall (another
principal, an address the record does not hold, a write) is refused at publish. Each wall gets a mutation entry that
removes it.

## Alternatives considered

- **An external pack per agency.** Each agency would carry a copy of the whole pack: every upgrade becomes a merge per
  agency (ADR 011 already refused full copies).
- **More config keys, one per need.** That is today's path. Each key is its own type, check and page, and none of
  them can add a message or change a condition.
- **Agencies write YAML or CEL freely.** That gives them the loader's power without its review. The declared bounds
  per table are that review, written once.

## Consequences

- The pack's declarations gain a "may change" block per table. A table without one stays the pack's alone.
- The runner reads a table through the agency's layer, cached by version. A missed cache invalidation would apply
  one agency's rule late, never another agency's rule, because the cache key holds the tenant.
- The console gets one editor shape for every table: the list, the draft, the preview, the history.
- Rights (the grant table), switchable rules and defaults from another record are the next tables, each with its own
  record of what it opens.

## How it is enforced or revisited

The two-agency test above, in `crates/server/tests/`, with mutation entries for each wall: the tenant of a read, the
check at publish, a stale draft, the preview sending nothing, and a job keeping its version. Revisited when the
second table (rights) is built: if it needs a different draft or publish path, this record is amended first.
