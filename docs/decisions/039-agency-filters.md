# 039. Filters an agency adds: from the server's catalogue, stored by id, never an access rule

- **Status:** proposed
- **Date:** 2026-12-23

## Context

A list's filters are fixed twice: the pack names the fields that may filter (`list.filter`), and a page file names the
ones a filter panel shows. An agency can hide or reorder what a page shows (ADR 030) but can add nothing. It wants to
choose its own filters from the data it has: which fields, how each looks, which values, in which order, on which
device, for which role, with which default.

The risks: a filter that tells a reader what they may not see (a value, a count, that a field exists); an agency that
takes a locked filter for a wall; a filter on an unindexed column that slows a list for everybody; one that breaks when
a pack upgrade removes its field; and a second filter language beside the kernel's typed one (`docs/filters.md`).

## Decision

1. **Adding is allowed for filters, and for nothing else.** ADR 030's rule stands for every other part of a screen: an
   overlay drops and reorders. An agency adds a filter only by naming an entry of the catalogue the server computes
   (decision 3). It adds no block: a page without a filter block gets none.
2. **A member of the screen document.** `filters` joins `labels`, `nodes`, `menu` and `terms` of ADR 030's document,
   so it has the same draft, preview, publish, history and restore:
   ```yaml
   filters:
     - page: page.learners
       node: filters                    # the page's filter block
       items:
         - id: f_region                 # stable, made at creation, never reused
           field: site_id.region        # a field of the list, or one hop to a linked record's
           look: list                   # chips | list | search | dates | date_shortcuts | yes_no | range | text
           op: in                       # one the kernel gives this field's type
           values: { pick: [north] }    # all | in_use | pick: ids and codes, in this order
           place: shown                 # shown | more
           labels: { en: "Region" }     # none: the field's own label
           devices: [web, mobile]       # the pack's platforms; none: every device
           roles: [coordinator]         # none: every reader of the page
           default: [north]
           locked: false
         - { id: f_site, field: site_id, look: search, op: in, parent: f_region }
   ```
   The order of `items` is the order shown. `items` replaces the block's pack filters for that agency; no entry for a
   block, or an empty document, shows the pack's.
3. **The catalogue is computed, not written.** For a list, the server derives every possible filter from the
   blueprint: the entity's own fields, fields of records one reference away, read-model counts and lookups, and the
   agency's own fields once they exist. Each entry has its label, group, type, the looks and operators the kernel's
   own table gives, whether it is in use, and, when it cannot be used, the reason. A new blueprint field appears with
   no code change. The catalogue holds names, never a value of a record, and only the settings' editors read it.
4. **What is never offered.** Every mark is judged on the entity that holds the field, so on a hop (decision 6) on the
   linked record's blueprint, and a count or a lookup carries the marks of the fields it answers by. A hop carries
   those of its reference too: a field of the linked record tells which record it is. A secret or a kernel-owned field
   is not in the catalogue at all, nor is a field of `self_view` or `guardian_view` (some people read it on their own
   rows only; ADR 004 lets only a filter the pack declares match one, under the read's mask), nor, on a hop, an
   internal field: the hop's condition is the linked record's `view`, which says nothing of `view_internal`, and a
   range would find a hidden date by halving. A
   sensitive field (health, special needs) is listed as not allowed until the pack names it in `list.filter`; an
   agency cannot allow it. The mark is new: a blueprint lists such fields in `access.sensitive`, and none does today,
   so each pack fills that list before its catalogue is opened to an agency. An internal field of the list's own
   entity (ADR 004) may be chosen. It is served to a reader who has `view_internal` on some row, and matches, offers
   and counts only the rows where they have it: the row mask that filters, sorting and grouping already follow. A
   reader who can have it on no row gets the page without that filter and nothing that says so. The catalogue marks
   such an entry, so the admin knows that not every reader of the page is served it.
5. **How a field outside `list.filter` becomes filterable.** Publishing a filter on it enables that field for this
   agency and that entity, in the records list, count and export alike. The kernel reads the enabled set from the live
   document inside the request's own tenant, and keeps of it only what the catalogue of the running release still
   allows: a field a release marks sensitive, internal on a hop, or removes is not enabled from that release on,
   whatever was published before. The same request from another agency gets `list.not_filterable`, as today.
   Before a publish, one read alone is open, to whoever may publish the filters: the values of a field the catalogue
   offers on a page with filters, among the rows they see, so that they choose from them.
   Saved views and `f.<field>` follow the same set. It opens filtering and nothing else: `group_by`, distinct counts
   and metrics keep the pack's `list.filter`, as the list's free search keeps the pack's fields. A field in the
   pack's list needs nothing.
6. **One hop, under the reader's rights.** `<reference>.<field>` compiles to a condition on the linked record inside
   the reader's view of it: a row whose linked record they cannot see, or can read as a summary only, matches no
   operator, `not_in` included, and neither does a row with no linked record, so the two cannot be told apart.
   `not_in` keeps a row whose linked record they see and whose field is empty, as it does on the list's own fields.
   `is_empty` and `is_not_empty` are not offered on a hop, for the same reason. No second hop, and no path through a
   list of references in this version.
7. **Values.** They come from the source of ADR 035 where the field declares one, so a linked filter is a `depends`
   between two filters (region, then city, then school) checked for loops in the same way. A filter whose parent is
   not served to this reader (another role or device, a field they never read, a stale parent) is served without
   `parent` and is not narrowed: nothing they receive names the parent. `in_use` reads the values
   present in the records the reader sees, narrowed by the other filters; a value held only by hidden records is
   absent and not counted. A picked record the reader cannot see is left out of what they are served, from the
   default too; a picked text (a town) is the agency's own wording, shown as a label is.
8. **A filter, even locked, is never an access rule.** `locked` keeps the control from being cleared, on the screen
   only; the same list asked without it answers every row the reader may see. The document says so where it is
   written, and the console shows that sentence beside the switch. What must not be seen is a policy (ADR 004).
9. **Publish checks everything and gathers every refusal:** unknown page, block or field; a field the catalogue does
   not allow, with its reason (sensitive); a look or operator the type
   does not take; a value that is no option; a parent that is missing or loops; a role the pack does not have; a
   repeated id; too many filters. Then, for a draft with none of these, the cost: a filter on a field with no index is timed on the agency's own data
   and is fine, slow (published with a warning) or refused. No index is created from a console.
10. **A pack upgrade never breaks a page.** A filter whose field or value is gone, or whose field the catalogue no
    longer allows (decision 5), is skipped when the page is served and listed as stale by the admin read, as in
    ADR 030 decision 7. One on a record or a field of the agency that is gone is listed apart, with those the person
    reading the settings may not see, and not told from them: the settings never say which records exist.
11. **Limits are declared keys** with a minimum and maximum: filters per block, values picked per filter, labels'
    length (ADR 030's), the page of values and its shortest search, the time a value read may take, and the two
    times that separate fine, slow and refused.

## Amendment to ADR 030

Decision 2's sentence that a tenant entry names no target gains one exception: an item of `filters` may name roles and
devices. Its general form, for every entry, is the row k-screen-targeting; when that lands, `roles` and `devices` here
become its `applies_when`, before any document has been published with them or by a migration of the ones that have.
Decision 4's subset rule becomes: nodes and fields of the result are a subset of the input's; filters are a subset of
the catalogue for that reader.

## Alternatives considered

- **Let an agency write a filter expression**: a language in a console, and no catalogue to say what is allowed.
- **Widen `list.filter` in the pack to every field**: every agency pays for it, and a field is then filterable by
  hand on the wire before anyone decided it.
- **Store labels or option texts**: a rename breaks the filter; ids and codes do not move (ADR 035).
- **Enforce a locked filter on the server**: it would look like access control without being checked as one: exports,
  links and counts would each need it. Rights belong in policies, where they are tested.
- **Create an index on publish**: a click in a console that locks a table and is paid for by every write.

## Consequences

- A list asked for a field the pack does not filter by reads the live document of its tenant first: one more read, for
  such a request only.
- A renderer draws what it is served; a look it does not know falls back to `list` or `text`.
- `/v1/screens/{entity}/live` serves them with the other live changes, for the caller's roles and the platform asked.
  `filter-panel@1` draws them on web, phone web and native (k-filter-ui); another filter block does not yet.
- Not yet: two hops, filters on lists of references, an agency's filter on a dashboard chart alone, a saved view on
  a linked record's field, the values in use of one.

## How it is enforced or revisited

- Kernel tests with a mutation each: agency A's enabled field refused for agency B; an internal field's filter absent
  for a reader who has `view_internal` on no row, and matching, offering and counting nothing on the rows where another
  reader lacks it; a value held only by hidden records absent from `in_use`; a hop through a hidden record matching no
  operator, `not_in` included; an internal field of a linked record refused on publish and on the wire; a filter
  served without the parent its reader is not served; a sensitive field refused on publish; one a release marks
  sensitive after it was published refused on the wire and listed as stale; an enabled field refused in `group_by`; a
  locked filter changing no answer of the API.
- A catalogue test over every blueprint: no secret, kernel-owned, `self_view` or `guardian_view` field is listed, on
  the list's own entity or on a hop, and no internal field on a hop.
- Revisit when a second hop is asked for, or when measured filters are refused often: both are signs that the pack
  should declare the field.
