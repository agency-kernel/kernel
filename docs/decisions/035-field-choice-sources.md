# 035. Field choices: one declared source, what is saved, and the closed transformer

- **Status:** proposed
- **Date:** 2026-12-22

## Context

A field whose value is chosen has one of three origins: a short fixed list, records of one of our own entities, or an
outside service (an address search). The choice often depends on another field of the form, and often fills other
fields (an establishment gives its address, postcode and town).

What exists: `rules.options` (a closed list in the pack, labels in i18n); `ref` with `ref_where` (records of one
entity holding fixed values, checked on every write under the writer's view; the id is saved); `create.copy` (fields
copied from a fixed parent, on create); read-model labels (a live copy of the target's display or of one of its
fields, H8); and a form `picker` that searches one records query. Nothing declares a filter that follows another
field, a copy that stays as it was, a retired value, a list a tenant owns, or an outside service.

The risks: a filter that only the form applies; a refusal that tells whether a hidden record exists; a condition
that compares a label, so a rename breaks it; typed code in the console; and an outside call steered by a tenant.

## Decision

1. **One source per field, declared on the blueprint field.** The kernel reads it for the write check, `/v1/meta`
   serves it to every client, and a form never repeats or overrides it. Three kinds:
   - **fixed list**: `rules.options`, unchanged. For values that code or conditions of the pack rely on.
   - **records**: `ref` and `ref_where`, unchanged, plus an optional `source:` (decisions 2 to 6).
   - **connector**: `source: { connector: <id> }` on a text field (decision 9). No `ref`: nothing of ours is linked.

   A list a tenant owns is not a fourth kind: its values are records (decision 8).
   ```yaml
   - name: school_id
     type: uuid
     ref: establishment
     ref_where: { usage: school }
     source:
       live: [active]                                  # target states that may be chosen anew
       depends:
         - { on: city_id, match: city_id }             # target.city_id = record.city_id
         - { on: situation, match: kind, map: { pupil: [primary, middle], student: [university] } }
       code: school_code                               # read-model label column holding the target's code
       fill:
         - { to: school_town, pick: town }
         - { to: school_address, join: [line1, postcode, town], with: ", " }
       search: { fields: [name, town], min_length: 2, page_size: 20, sort: name, label: "{name} ({town})" }
       auto_select: true
   ```
2. **The id is saved; a code is kept beside it; a label is never compared.** `ref` stays the only link. `code`
   names a read-model label column of the same field that copies one text field of the target (`field:`, H8: the
   kernel writes it, no caller does). The target's code field must be out of the target's `update` fields and of
   every command's fields, so a code never changes once created. A condition compares the id or the code column,
   never a display label: ids differ per tenant, so a pack's condition uses the code and a tenant's may use either.
3. **`depends`: the filter follows the record.** Each entry compares one field of the target (`match`) with one value
   of the record as it will be stored (`on`), defaults, copies and command `set` included. All entries must hold.
   - `match` equals the value. Where `match` is a multi-select or a list of references, it holds the value; with
     `or_empty: true` a target whose `match` is empty also passes ("none set: any").
   - `map` turns the value into the closed list of `match` values it allows. A value with no line allows nothing.
   - `on: $roles` reads the caller's roles, resolved by the server; the allowed values are the union over the roles
     (`map` is required). `/v1/meta` answers the caller's resolved values, never the map. There is no `$mode`: a mode
     is sent by the client today (`audience_mode`), so it can narrow what is shown (the picker query) and is no wall.
     A mode that is a field of the record is an ordinary `on`.
   - `on` may be a multi-select or a list of references of the record: the target fits when it fits one of its values (an exit reason for a
     person seen in person or remotely).
   - An empty parent allows no choice (`when_empty: any` lifts the filter instead, declared case by case).
   - Entries form no loop, and `on` and `match` are not internal fields (ADR 004): a refusal would tell their value.
4. **The server refuses what the picker would not offer.** After the row is written and the edit right is checked, in
   the same transaction (as `ref_covers`), for every source field the write set or whose `on` field it set:
   - the target is read under the **writer's view**, with `ref_where`, `depends` and `live` in one query;
   - a value the write sent that is not found is `field.ref_not_found`, the answer for unknown, hidden and outside
     the filter alike (no oracle);
   - a value the write did not send, whose parent it changed, is `field.choice_outdated` (422, params `field`, `on`)
     when the same query does not find it. Hidden and no longer matching give this one answer. The server never
     clears a value silently: the form clears it and sends the null.
   - A list of references with a source is checked as one list: every id must pass. A plain list, without one, keeps
     the ids the record already holds, seen by the writer or not, and only an id it adds is checked.
   - `live` applies only to an id the record did not hold before the write: a retired target stays readable and
     stays valid on the records that hold it, and is refused to new ones. `depends` applies to every id checked.
   - `generated_by: <field>` names the uuid field that holds the record a row is generated from (a session's series, the
     series a series was split from). A row **created** with it set takes that record's values, so `live` is not asked:
     a running series keeps its retired items. Every later change of the row is asked. Only where the module alone
     creates the rows (`create: { module_only: true }`), else a caller would skip `live` by setting the field.
   - `$roles` entries also apply only to an id the write adds: another person's later edit does not undo a choice.
5. **`fill`: copies that stay as they were.** One choice writes other fields of the record through a **closed list of
   operations**. Nothing else exists: no expression, no template language, no code typed in a console.

   | Operation | Gives |
   |---|---|
   | `pick: <field>` | that field of the target; `$label` is its display |
   | `join: [<field>…]`, `with: <text>` | the non-empty values as text, in order, separated by `with` |
   | `pick: <field>`, `map: { <value>: <value> }`, `else: <value>` | the mapped value; without `else`, null |
   | `split: <field>`, `on: <text>`, `to: [<field>…]` | the parts, left to right; the last field takes the rest; a missing part is null |

   - Copies are written when the source field changes, never when the target changes later: that is a snapshot. A
     copy that must follow the target is a read-model label, not a `fill`.
   - **Locked or editable is where the field is listed**, with no new flag. A `to` field outside `create`, `update`
     and command fields is locked: the server alone computes it, and a client that sends it gets today's
     `field.not_creatable` or `field.not_updatable`. A `to` field a client may write is editable: a value sent wins,
     and the server fills it only when the write changes the source and leaves it out. `/v1/meta` says which.
   - Clearing the source clears locked copies; an editable copy keeps its value unless the write sends one.
   - A choice the form rules (ADR 033) clear counts as cleared from the start: none of what it would have brought is
     written or meets a `required`. A choice copied from the parent (`create.copy`) brings its copies too, and is
     refused where the writer may not see the chosen record.
   - A copy that lands in a field the caller could send counts as sent by them (`self_update`); a locked one is the
     server's.
   - A choice's copies count as written when the kernel decides, from the names alone, which hidden fields a write
     reads: a rule that runs for a copy answers `field.hidden` as it does for a field sent (ADR 004).
   - Filled values pass the same field rules as sent ones (length, options, format) before anything is written; a
     refusal names the `to` field.
   - Checked at load: types fit; a `to` field is a plain nullable value of the same blueprint (not a reference, the
     lifecycle field, an access attribute, an internal or kernel-owned field), filled by one source only; a read
     field is not internal on the target, so a copy never shows what the target hides from its own readers.
   - The target is read once under the writer's view, after the reference check, and locked `FOR SHARE`.
   - `fill` needs a single reference or a connector, not a list.
6. **`search` and `auto_select` are presentation.** Search fields are among the target's `list.search`; `sort` among
   its `list.sort`; `label` is a display template over fields that are not internal. The list's own maximum
   caps `page_size`. They change what is offered, never what is accepted. The options are read from the target's ordinary
   records list, under the caller's view: no second read path, so every `match` field and the state field of a `live`
   source are in the target's `list.filter` (checked at load). `auto_select` picks the only option left once the parents
   are set, in a new record or after the user changed a parent, never on opening a record. A dependant is disabled while
   a parent is empty; when a parent changes, the form clears a single choice and prunes a list to what still matches.
   In the form, the same choice made again fills nothing, and a choice the form made by itself leaves a field the
   person wrote in; their own new choice replaces it.
   In one form per row of a repeat, a picker may leave out what the same field holds in the other rows
   (`distinct_in_repeat`), saved or typed; the rule itself is a unique index of the pack.
7. **"Other" is its own field.** `source: { other: <text field> }` offers "Other": the reference stays null and the text
   goes in that field. Never a fake id, never a word saved as one. Both set is refused (`field.other_with_choice`, 422)
   on a single reference; a form that requires the choice accepts either. Create-new in the picker is the target's
   ordinary create, offered when the caller may create it, after a search for the same text.
8. **Option lists are records.** A tenant adds lists of its own as `option_list` records and their values as
   `option_value` records: a new list is data, never a release. They are entities of their own, beside the pack's
   reference item, whose kinds stay a closed list because the pack's fields name them and give them their own rules.
   A value has a code (fixed once created, as a list's), a label, a label per language, an order and a state. Retiring
   is the lifecycle's archive, never a delete; a field that takes only live values says so (`live`). The stored label
   copies of H8 hold the default label; the label per language is read from the value.
   - **A pack's field names a list by its code**, since ids differ per agency: a value carries its list's code, copied
     when it is created (`fill`), so `ref_where: { list_code: pair_end }` or a `depends` on `list_code` is enough.
     An agency without that list is offered nothing, and the field stays empty.
   - **Two live values of a list never share a label** (`option_value.label_taken`): nobody could tell them apart. A
     retired value leaves its label free, and comes back only while it still is.
     The text is compared as typed, and two writes at the same moment may both pass: the key of a value is its code,
     which the database keeps unique. Either of two such values can be renamed or retired.
   - **A closed field that becomes an agency's list keeps its old field.** The choice is a new reference beside it; a
     rule or a command that needs an answer takes either, and a write that gives the choice empties the old one where one
     command writes both. Records from before keep their value and its label; nothing is rewritten.
   - A command input that writes such a reference is served with its source, its dependencies on what the command itself
     sets already resolved: the command for an absent provider offers the provider's reasons.
   - A command that cascades hands its choice on: a cancelled group gives its children its own reason, checked on the
     group. A child takes it even when its own fields would offer another list (a remote child of a group in person);
     the value must still be live and visible.
   - A record rule reads the chosen record's `code` column, stored with the choice, and its yes/no answers, and no other
     copied label (refused at load). An agency may change such an answer, so only a rule judged when the choice is made
     reads one (`on_set`, checked at load). `needs_detail` of an option value is one: chosen as the reason a pair ends or
     a session is cancelled, it is refused without a detail. No rule asks for a detail by the code `other`. A field hidden from some readers has no such column, so
     "other" there is a text field of its own (decision 7), never a value of the list.
9. **Connectors go through the server.** A port (ADR 010) `Lookup` in `kernel-api`: a query text in, at most a page of
   suggestions out, each a label and the connector's declared output fields. `fill` reads those outputs with the same
   operations.
   - The text is what is saved. No id of the outside service is stored, and typing freely is always allowed: a failed,
     slow or switched-off lookup never blocks a form.
   - The server cannot check an outside answer again without calling out inside a write, so a connector's `to` fields
     are always editable (checked at load) and are ordinary user input to every rule. The field itself takes the
     suggestion's label, or the part an entry of `fill` gives it.
   - The host belongs to the adapter: a constant of the deployment, never a tenant value, a parameter or a redirect.
     HTTPS only, no redirect followed, and the address is checked after DNS: private, loopback, link-local and other
     internal ranges are refused, and the connection goes to the checked address (no second resolution).
   - Off by default per tenant, a declared key; also declared: minimum length, timeout, answer size, cache time and
     size, and calls per minute per person and per tenant (ADR 026 buckets).
   - The cache is keyed by tenant: another tenant's timing says nothing. The text typed is personal data: it is not
     logged, traced or put in a metric or an error.
   - The adapter shipped first is a simulator. A real one is a separate decision of the owner.
10. **Seam with form conditions** (ADR 033, lane K-FORM; agreed 22 December). A condition reads the stored fields of
    the record and, for a source field, its `code` column, which the server resolves for the record as written; any
    other label column is refused at load. The order in one write is: values sent, the reference check, `fill`, form
    rules (including what happens to a hidden field's value), locks, the edit check, the write, then the record rules
    and decision 4, both on the row as stored and in the same transaction. So a condition sees filled values, and a
    source hidden by a condition and cleared by it is checked as empty. A condition decides whether a field is shown,
    required or locked; the source alone decides which values it takes. The server clears a value only where a form
    rule says so: an outdated choice is refused, never cleared.
11. **A field another field says is read, not typed** (amendment, 26 Dec 2026, k-school-core). A blueprint's `coded` names
    the field, the text field it is read from, small tables of first digits and codes, and the tenant's setting that picks
    one of them or `none`. The kernel reads the code on every create and update that writes one of these fields. A write
    that sends another code is refused with the declared reason, whatever its letter case or the spaces around it; one that sends back the stored
    code beside a new number, as a form does, takes the new one. The write's event names a field it filled, so an
    automation on it runs; no command may write these fields, and no lock may hold the code. Where no code is read (another country, an unknown number, no table) the field is
    typed by hand, and a stored code that only the old number gave is emptied. A form rule that requires the field is judged
    on what was sent, before the code is read: require the number it is read from, not the code. A site's department is the first use.
    Turning the setting on changes no stored record: one without a code takes it the next time a write names its number,
    even unchanged. A place served from a neighbouring district's post office reads that district: an agency with such
    sites sets the table to `none` and types the code.

## Alternatives considered

- **The filter in the form only** (picker arguments): the API would take any id, and every client would repeat it.
- **Saving a code instead of an id**: loses the reference check, the reader's masks and the label cascade.
- **Saving the label**: a rename breaks every condition, filter and match on it.
- **CEL for `depends` and `fill`**: one more expression language user, but a filter must compile to SQL under the
  writer's view, a tenant's console must be able to draw it, and a loop or an internal field must be found at load.
- **Clearing an outdated dependant on the server**: a client that did not know the rule would lose data unseen.
- **A `locked: true` flag on `fill`**: a second way to say what the closed write lists already say; they could disagree.
- **A kernel table for option lists**: a second kind of reference, with its own view rule, picker and labels.
- **Calling the outside service from the browser**: every tenant's typing goes to a third party with no switch, limit
  or cache, and the page's content policy would have to allow it.

## Consequences

- `Field.source` in the blueprint format and `source` in `/v1/meta` (additive, a contract change).
- A code field used by a source becomes fixed after creation; a pack that let it be edited stops doing so.
- A write that changes a parent must send the dependants it clears. A client that does not is refused, not corrected.
- One more query per source field written. None for a field without `source`.
- Not yet: a code column for a list of references (a condition on a list compares ids), and a tenant's own source on a
  tenant's own field (its ADR follows; it reuses this declaration unchanged).

## How it is enforced or revisited

- Load checks refuse each invalid declaration named above, one test each.
- Kernel tests with a mutation entry each in `tests/mutations.d/ksrc.yaml`: a value outside `depends`; the same answer
  for unknown, hidden and outside; a parent changed under a kept dependant; a retired value refused to a new record and
  kept on an old one; a `$roles` map; a locked copy computed by the server; another tenant's list or target.
- Connector tests on the simulator: off by default, limits, timeout to free typing, the internal-address refusal after
  DNS, no typed text in the logs.
- A fitness check that no condition compares a label column.
- Revisit when a source needs an "or" between `depends` entries, or an operation outside the table: extend the closed
  list here, never with an expression.
