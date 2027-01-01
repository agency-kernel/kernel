# 033. Form rules: one declared condition for visible, required and read-only, checked by the server

- **Status:** proposed (lane K-FORM, k-form-rules-adr)
- **Date:** 2026-12-22

## Context

A field is often shown, required or locked depending on another answer, the kind of the chosen record, the caller's
role, the record's status or a date. Today a page says this in two display-only ways that no server check follows
(`show_if` and `required_if` of a form field, `spikes/s4-ui`), while the server has three checks a form cannot read
ahead of time: an input's `required_when`, a command's `requires` and `requires_when`, and record rules and locks.
So a hidden answer stays stored, a condition is written twice and drifts, and an API caller skips the form's half.

## Decision

1. **Declared once, on the entity.** A blueprint gets an optional `form_rules` list. A page declares no condition
   that the server should know: it lays fields out, and the renderer reads the rules from `/v1/meta`.
   ```yaml
   form_rules:
     - id: support_detail                  # immutable id (ADR 011), unique in the blueprint
       fields: [support_kind, support_note]
       visible: "record.needs_support == true"
       required: "record.support_kind == 'other'"
       when_hidden: clear                  # clear (default) | keep | refuse
     - id: support_detail_provider
       fields: [support_note]
       applies_when: { audience: [tutor] }
       read_only: "true"
   ```
   `visible`, `required` and `read_only` are CEL (ADR 015) giving a boolean; each is optional (shown, not required,
   editable). A command's `inputs` take the same list under the command (`commands.<c>.form_rules`), with `inputs`
   besides `record`: the record before the command, with the caller's fields, since the command's own `set` may read
   the inputs. An input's rule has no `read_only` and no `keep` (nothing is stored under an input), and an input with
   `required` or `required_when` takes none: those are checked before the record is read. A field the entity always
   requires stays declared as today (not nullable).
2. **What a condition reads.** Only what the server knows by itself, never a value the client asserts about itself:
   - `record.<field>`: the record as the write leaves it (stored values, then the caller's, then the command's `set`
     and its new state). Status, mode and any programme field of the record are read here;
   - `related.<relation>.<field>`: an attribute of the chosen option, through the blueprint's single-record
     `relations`, read under the caller's own access. A record they cannot see reads as null, like no record (what
     `read: visible` does in a record rule), never as a refusal that would tell it exists;
   - `record.<code column>`: the stable code of a chosen record, where the field's source declares one (`source.code`,
     ADR 035). The server reads it for the record as written, before the write stores it;
   - `now` (a timestamp) and `today` (a `YYYY-MM-DD` text in the tenant's `tenant.time_zone`);
   - `settings.<name>`: the tenant's own value of a declared setting, named in the rule (`settings: { <name>: <key> }`),
     so each agency decides what is asked without a pack of its own. Load takes an int, bool, text or text_list key
     that holds one value for the whole tenant (no org-unit scope, no targets) and is not secret, one name for one key
     in the blueprint, and refuses a name no condition of the rule reads. A write reads it in its own transaction; a
     changed setting, like a changed related record, refuses nothing until the next write that touches the field;
   - the caller's role, through `applies_when: { audience: [...] }` only (decision 3), never as a CEL variable.
     `platform` and every other caller-supplied target is refused in a form rule: a client could pick its way out.
3. **Several rules on one field.** Each property of a field is a slot of ADR 011: the matching rule with the most
   conditions wins, and two that tie with different values are refused at load (`targets::check_slot`), then at
   resolution. The audience is the resolved principal's roles. Order in the file never decides.
4. **Codes, never labels.** A condition compares an id or a stable code. Load refuses a literal compared with a field
   that has `options` (or the lifecycle field) and is not one of them, a literal compared with a uuid field (name the
   target's code through `related` or the field's code column), a literal compared with a text of a related record
   that can change after its creation (any field in its `update` list or a command's fields: that is a label), and a
   label column that is not a declared code. A rename therefore never changes a condition.
5. **A hidden value has a declared fate**, applied by the server whoever writes:
   - `clear`: the write stores the field's empty value (null, or the declared default of a field that is not
     nullable), whatever it held and whatever was sent;
   - `keep`: the stored value stays; a write that changes it is refused (`form.field_hidden`, 422);
   - `refuse`: a write that would leave the field hidden with a value is refused (`form.field_hidden`): the person
     empties it first.
   A hidden input is dropped before the guards, the `set`, the history and the automations read it, or refused.
   Other rules read a hidden field as the write leaves it: empty after `clear`, the stored value after `keep`. Rules are
   therefore evaluated in dependency order (a field after the fields its `visible` reads); a cycle, a field reading
   itself included, is refused at load. A hidden field is neither required nor checked for read-only.
   **Who writes never erases:** a field whose `visible` has a rule with an `applies_when` must be `keep` (refused at
   load otherwise). Else a tutor's edit would clear, or be refused over, an answer only a coordinator is asked.
6. **Required and read-only.** A shown field whose `required` holds and that is empty (null, blank text, empty list)
   is refused with `form.field_required` (422). A caller's value that changes a field whose `read_only` holds is
   refused with `form.field_read_only` (409); what a command `set`s itself is not the caller's. Both ask a person, so
   they are checked on writes whose cause is `user` only: a timer or a flow cannot answer a question, and a
   conditional requirement must not block an expiry. `read_only` is judged on the record as written, so unticking
   "same address" and typing the new one is one save. It is not an integrity rule: a field that must not change once
   something is true is a `locks` entry, judged on the record before the write.
7. **When a rule is checked.** A create checks every field. An update or a command checks a property of a field when
   it sets the field (its `set` and state included), or a field that the property's condition reads, a cleared one
   included; `required` also when its `visible` is checked again. So an unrelated edit of an old record is not refused
   by a rule a pack upgrade added, and a change in a related record or the passing of a date changes nothing until the
   next write that touches the field. A value sent again unchanged is not a change of a kept or a read-only field.
8. **Place in the write path.** After the caller is known to see the record (404) and after field masks: the internal
   fields among the touched ones, and those their conditions read, count as touched by the write, so a caller without
   `view_internal` gets `field.hidden` whatever they hold (ADR 004). Which fields those are is told from the names
   written, never from values. A field a rule may clear counts as written there too, for every check it sets off: a
   record rule with `on_set` and the rules of dependent records. A create that touches one is judged by the mask of the row it inserts, so its form
   refusal waits for that answer. A condition on a related record's internal field, or on an internal field for one
   that is not, is refused at load: the form would tell it. Then, in one write: the values sent, the reference check,
   a source's copies (`fill`, ADR 035), the form rules, then locks, the edit check, the write, record rules and the
   source check, which all see the cleared fields as fields of the write. Every form refusal of a write is answered at
   once. A preview (`dry_run`) runs the same code.
9. **Rules never widen access.** Cedar decides who may read and write; a visible, editable field is still refused by
   Cedar, masks, the closed field lists and self-edit lists. A rule hides a question, not data: a value that a role
   may not read is an internal field (ADR 004), and `/v1/records` keeps answering a stored `keep` value to whoever may
   read it.
10. **Load checks.** CEL is type-checked against the blueprint (`manifest::cel`) and limited to what both engines
    implement alike: literals, the variables above, `== != < <= > >=`, `&& || !`, `in`, and `size()` of a list
    field or a list setting (the engines count a text differently). A comparison takes values, not conditions, and a list holds literals only
    (a field in one would escape the check of decision 4). Refused as well: the record read whole, an unknown
    field or relation, a `many` relation or one with `read: kernel` (the form could not know it, and the refusal would
    tell), `visible` on a field a create always requires, on the id, the lifecycle field, a kernel-owned field or one
    fixed at creation; `clear` for a field that is in no write list of a person who may set its condition by self-edit
    (they could never save); `keep` on a command input (nothing is stored); an expression over
    `forms.expression_max_length` (500 characters) or more than `forms.rules_max` rules in one entity (100).
    A file field takes no rule: an upload writes it, never a record write (ADR 031). A condition
    may only compare it with null: a form and the server need not hold a file in one shape.
11. **An error never opens.** An expression that fails (an order comparison with null) counts as true: the field is
    shown, required, read-only. A half of `&&` or `||` that settles the answer wins over a failed one, on either side
    (the server decides these itself: its engine did not). A rule on a related record therefore starts with
    `related.<relation> != null &&` when no record means no. It is the reading of `required_when` and locks today, and
    the renderer does the same.
12. **Served, and evaluated as the person types.** `/v1/meta` carries, per field and per command input, `form: {
    visible, required, read_only, when_hidden }` already resolved for the caller's roles (no role list is sent), and
    once per entity `form: { relations, defaults, time_zone, settings }`: the relations and code columns those expressions
    read (`{ name, entity, on, to }`, `{ name, of, field }`), the defaults a create starts from, the zone of `today`, and
    the value of each setting that the caller's own conditions read, no other. A rule without an audience is everyone's,
    so its settings are told to every reader of the entity's form, except those that only a command's inputs read: they
    go to nobody who may never edit such a record, so can run none of its commands. The
    renderer evaluates them over the form's values laid over its record, and reads the chosen related record through
    the ordinary records API, so it knows only what the caller may read. A read-only field is not sent and shows its
    stored value (a create's: the default), which the other conditions read too: what was typed before it locked comes
    back when it unlocks. The preview stays the authority: when they
    disagree, the server's refusal is shown. Both evaluators run one shared case file
    (`crates/manifest/tests/form-rules.cases.json`), nulls, errors and chains included; a construct on which they
    differ leaves the closed list of decision 10.
13. **Groups, tabs and steps have no rule of their own.** One is shown while at least one field laid out in it is
    shown. To make a whole group conditional, name its fields in one rule: the server then enforces the same thing,
    which a condition on the group alone could not. A tab or page chosen by role or target stays ADR 011, 012 and 030.
    One form may hold variants: `applies_when` on a group or a field (roles, platform; both must hold) says which
    readers get it. A field laid out twice is asked once, for a person who holds the roles of both variants. A
    reader sends no value for a field laid out for others only, a prefilled one included. The server never reads
    `applies_when` and hiding a field this way protects nothing; for a tenant on the records API, the UI validator
    refuses a form in which a role that may send it lacks a field it needs. What depends on the record stays a rule.
23. **A repeated group is one form per related record.** The page's `repeat` draws the form once per row of a list;
    `item.<field>` reads the row and `item_title` names the form. Each form is saved by its own existing write, with
    that write's access, rules and version check: a refused one stays open with its reason and the others stay saved.
    There is no write of several records at once. Each form says whether it is saved; a save never leaves the page nor
    drops what is typed in the others. A form that was drawn stays in its place until the page or its parameters
    change, whatever the list answers later (another order, fewer rows, an error); one whose row now names another
    record to write to starts afresh. A form that makes a record per row makes one: it is locked while its write is on
    its way, kept on the phone until the network is back included, and once it went through. A refused one opens again
    with its reason, which stays until something is changed. Drawn anew (the page or a tab opened again), it offers its row again, so the
    list leaves out the rows already dealt with, or offering them again is meant.

### What it replaces

| Today | From now on |
|---|---|
| `show_if` on a records form field | A `visible` rule. The key stays as a display-only narrowing for fields with no rule; both on one field is refused by the UI validator |
| `required_if` on a form field | A `required` rule. Same transition; both keys go in the next major version of the form block |
| `required_when` on a command input | Kept: shorthand for a `required` rule on that input. Both on one input is refused |
| `requires`, `requires_when` on a command | Kept: what a record must hold to be handed in. A draft may miss it; a form rule holds on every write that touches the field |
| `rules`, `locks` | Kept: integrity of the record for every writer and cause. A lock may name commands it lets through (`except`): one command that says who runs it and why, never a plain or bulk update |
| `show_if` on nodes, tabs, menu items | Unchanged: principal only, decided at compile (ADR 012) |

### Seam with field sources (ADR 035, lane K-SRC)

A source decides **which values** a field takes, what a choice copies into other fields (`fill`) and when a choice is
outdated. A form rule decides **whether** the field is asked, required or locked. Copies are fields of the write and
are applied before the rules, so a rule may read or clear a copied field; a source field that a rule hides and clears
is checked by its source as empty. A condition on a list the tenant owns reads the item's code. An outside service is
read only through the fields it filled, never called from a rule. The server clears a value only where a rule declares
`clear`; an outdated choice is refused, not cleared (ADR 035 decision 4).

## Alternatives considered

- **Conditions in the page, copied to the server at compile:** two pages of one entity would give two server rules, and
  an API caller has no page.
- **Reusing record rules for everything:** a rule refuses, it cannot say "hidden", clear a value or tell a form why.
- **The server answers each field's state on every keystroke:** one evaluator, but a round trip per key and no form
  without a network. The preview already corrects a wrong guess.
- **Roles as a CEL variable:** a second targeting vocabulary beside `applies_when` (ADR 011, H10), and the expression
  sent to the browser would list the agency's roles.
- **`visible` errors read as hidden:** with `clear`, a failed read would erase data.

## Consequences

- A contract change: the blueprint key, three reasons and `form` in `/v1/meta`. A pack without `form_rules` behaves
  as before.
- A client that sends a hidden field with `clear` gets no error; the answer (and the preview) shows the stored value.
- Not here: start values copied from another record (k-form-prefill-lock), and onboarding steps skipped when all their
  fields are hidden (a change of ADR 032's module).

## Rules an agency writes (added 26 Dec 2026, k-tenant-conditions)

An agency shows, asks or locks a question under its own condition, without a pack of its own. Decisions 2 to 13 hold
for its rules too, except where one of these says otherwise. "Pack rule" below is a rule of the blueprint.

14. **A setting, not a second store.** The rules are one value of the config registry, `forms.agency_rules`, of a new
    type `form_rule_set`, for the whole agency (no org unit, no group) and set by it alone: no pack or platform value.
    It is declared high risk, so a publish asks for a typed reason. So the rules have the draft, the publish, the
    versions, the restore and the dry run of every setting (ADR 011, 029), and no table or trail of their own. A
    blueprint says whether it takes them (`agency_rules: open`); none does until its pack says so. It lists what its
    create and its update take, or does not load: a field the kernel or a module writes by itself is no question.
    ```yaml
    - id: ask_school_year             # made by the console; unique in the set, and no pack rule's id
      entity: individual
      command: null                   # or a command of the entity: the rule is then on its inputs
      fields: [level_id, x.school_year]
      applies_when: { audience: [coordinator] }
      visible: "record.kind == 'learner'"
      required: "record.status == 'active'"
      read_only: "record.status == 'archived'"         # each of the three is optional
      when_hidden: keep               # keep | clear | refuse (decision 16)
      place: { page: page.learners, node: school }     # only when made from a section or a tab
      note: "Asked since the 2027 funding file"        # for the console alone, never served in a form
    ```
    `true` and `false` are conditions too. "Shown to coordinators only" is `visible: "false"` for everyone and
    `visible: "true"` for them: the entry naming more wins (decision 3), as in the pack's own rules.
15. **It only narrows, by construction.** What a form and a write obey is made of both rules of the field:

    | | |
    |---|---|
    | shown | `pack.visible && (agency.visible \|\| pack.required)` |
    | required | `pack.required \|\| agency.required` |
    | read-only | `pack.read_only \|\| agency.read_only`, the agency's part as the next paragraph says |

    So an agency never shows what the pack hides, never frees what it locks, and never lifts what it requires by hiding
    it: while the pack requires the field, it stays shown. A missing pack rule reads as shown, not required, editable.
    Several agency rules on one field follow decision 3 among themselves, then join the pack's. Each part is joined in
    parentheses and keeps its own length limit. A failing part gives the answer decision 11 gives it alone, so the
    joined text is what `/v1/meta` serves and both evaluators run. Access is untouched (decision 9).

    **It leaves a way to save.** On a field that has a `required` rule, the pack's or the agency's, or that is one of
    ADR 030's kept fields (required on create, or by a command's `requires` or `requires_when`), the agency's
    `read_only` holds only once the stored value is filled: else the empty field is asked for and refused at once. It is
    served apart (`read_only_once_filled`). This and the names `record.x.<code>` (a choice by its code, never its
    label) are the two things both evaluators learn; both go in the shared case file.

    **A field the agency added** (`x.<code>`) has no pack rule. Where its definition says `required` (ADR 038 decision 6),
    that asks for it only while the agency's own rule shows it, so a rule may hide it; and an agency `read_only` waits
    for its value like on a kept field.
16. **One fate per field.**
    - The pack's rule has `visible`: its `when_hidden` decides. An agency rule may leave it out, or say the same;
      another is refused. Where the pack clears, the check warns that the agency's condition will then erase values.
    - Elsewhere the agency's rule decides, `keep` unless it says so: erasing is a choice the console words as one.
    - Only `keep` is taken when any part of the joined `visible` has an audience, `pack.required` included (decision 5:
      who writes never erases); on a field with a pack `read_only` or named by a `locks` entry; and on one that a
      command's `set`, a `fill`, a copy or an automation writes. A pack rule that clears such a field takes no
      agency `visible`.
    - `keep` under an agency rule refuses only a value the caller sent. What a command sets, a copy or an automation
      writes is stored: an agency hides a question, it does not stop the pack's own commands.
    - The questions of an agency are a person's. A write by an automation, a timer or a webhook, and what a cascade
      writes on its way, go by the pack's rules alone, on fields and on a command's inputs: nothing of the agency's
      refuses, asks or clears there. What such a write leaves under a hidden question stays until a person's own write.
    - It is one for every role: where the pack hides the field for some roles only, its word holds for the others.
    - An input has nothing stored: its default is `clear`, `keep` is refused, and a rule by role may clear it, as in
      the pack's rules.
17. **What it names.** Fields of the blueprint that a person may write and the agency's own (`x.<code>`, ADR 038), of one
    entity. Its conditions read what decision 2 lists, and `record.x.<code>`, but no setting: the rule is already the
    agency's. Role is `applies_when: { audience }`; mode, programme and status are read from the record or one of its
    single relations, where it has them. What an app says of itself (platform, the mode of a screen) is refused as in
    a pack rule. Refused as well, on the joined rules like on the pack's: all that decision 10 refuses, and
    - `visible` on a kept field (decision 15): a command could then never run (`config.form_rule_blocks`). A pack record
      rule that reads the hidden field is a warning: the check cannot tell what it needs;
    - `required` on a field its own person alone changes (`access.own_only`): staff could then save nothing. Hidden, such
      a field keeps its value, in a pack rule too;
    - `visible` or `required` on a field that follows another record (ADR 046 decision 8);
    - a condition on a field that some readers of the ruled field may not read, as decision 8 does for an internal
      one: for an agency's field that means a `read_by` narrower than the ruled field's.

    **It binds who can answer.** For a writer who does not read the ruled field on that row, or whose write goes through a
    closed list without it (a create's fields, an update's, `self_update`), an agency rule does nothing: it asks
    nothing, refuses nothing, clears nothing, and its field does not count as touched (decision 8). A self edit thus never
    clears a field outside it, which decision 10 refuses of a pack rule at load. So no pack command
    starts to answer `field.hidden`, and nobody learns of an agency's field from a refusal (ADR 038 decisions 4 to 6). A
    field that an update lists and a create does not is thus asked at the first update that touches the rule. A refused
    create is judged again on the row it made, by what its writer reads there; what the pack alone refuses stands.

    A guardian's edit of their child (`guardian_update`) is bound like the person's own. They read most of that record as
    null (ADR 004, a summary), so a rule whose condition reads one of those fields, or a related record, does nothing
    for them: a refusal would tell what it holds. On a child they add, what they gave themself does count.
18. **A section, a tab, a screen.**
    - One that lays out questions of a form: the console writes a rule on those fields, with `place`. The server
      enforces it like any other, and the section goes when its last field does (decision 13). At publish, a field
      laid out there that the rule does not name is reported (`config.form_rule_place_changed`, a warning): a pack
      upgrade may have added it.
    - Any other (a list, a chart): an entry with `place` and no `fields`. It takes `visible` and `applies_when` alone
      and is **display only**: the console says that it hides a place and protects nothing. Its audience is settled on
      the server, by the `narrow` of ADR 030, which can only drop. Its condition, on the record the page shows, is served
      with the node and settled by the renderer, which has the record; there it reads no internal field and no
      agency field, since a place that goes would tell them. A page that shows no record takes an audience alone.
    - A whole screen: an audience alone. Its menu entry goes, and opening it answers the screen "not shown to your
      role", declared once by the kernel's own pages. ADR 030 decision 2 says so too.
    - It is a drop of its own: a place this hides stays hidden whatever overlay entry, targeted or not, the reader's
      screen takes, and a place an overlay hides is not brought back by a condition that holds.
19. **Refused when saved, not found out by a family.** Every write of the value runs one check: the settings document,
    the draft's save, the publish, the restore of a version, a tenant's creation and the kernel's own setter, besides the
    dry run of a pack upgrade. Each refusal names the rule and the field:
    - `config.form_rule_never`: a condition that no record makes true, unless by an error;
    - `config.form_rule_loop`: a cycle among the joined `visible` conditions; it names the pack rule that takes part. A
      `required` or `read_only` that reads its own field is no loop;
    - `config.form_rule_unseen`: a field that can never be both required and shown, for one set of roles. Required
      always and shown sometimes is an ordinary rule, and so is a field that a `visible: "false"` hides from one of
      the roles: whoever holds it is not asked;
    - `config.form_rule_not_open`, `config.form_rule_unknown` (a field, option, role, page or node that is not there),
      `config.form_rule_fate` (decision 16), `config.form_rule_reads` and `config.form_rule_blocks` (decision 17),
      `config.form_rule_tie` (two rules naming as much, for one role), `config.form_rule_format` (a repeated id, a
      member unknown), `config.form_rule_limit` (decision 22).

    Two warnings are about screens, for a `required` rule: `config.form_rule_kept`, the overlay entries that hide the field
    from a form and no longer do for the readers the rule binds (ADR 030 decision 5: the rule wins); and
    `config.form_rule_not_asked`, no form of the entity (or of the command) lays the field out for a role the rule
    binds, on the screens as that role gets them. It is no refusal: records also come from an import or a call. The
    answer counts the pack's own rules too, so the console can show both.

    What a condition can meet is what the kernel can prove, field by field, on each alternative of it: two
    different values at once, a value outside the options, an empty range, null and a value. The literal `false` is meant,
    and is not refused. A comparison of two fields is taken as possible. A condition that holds only because a part of
    it fails (`record.n > 10 && record.n < 5` on a record without `n`, decision 11) is refused: nobody means it. The
    check may miss a condition that cannot hold.
    An agency condition with more than `forms.rule_alternatives_max` alternatives (64) is refused, so that the check
    stays short; where the pack's part takes the joined one past it, the check says it could not prove it (a warning).
    What it tries of two conditions together is counted for the whole entity: past that count it refuses nothing more.

    A restore is all or nothing: a version with a rule that no longer passes is refused whole, naming the rule.
20. **When the ground moves.** A pack upgrade, an archived field, a `read_by` changed after the publish or a lowered
    limit can break a rule that passed. So the pack's rules are resolved and ordered first, without the agency's, and
    always apply. Then each agency rule that fails any check of decision 19 is left out whole, and a loop or a tie
    leaves out every agency rule in it; what is left is judged again without them: records stay writable, no error
    reaches a person, and the console marks the rule. What brings the rule back is the field, the option or the reader
    coming back. The dry run of an upgrade lists the rules the candidate breaks; its export carries the agency's field
    definitions, or it could not judge `x.<code>`.

    **One rule set per write.** A write reads the set once, in its transaction, and uses it for the masks, the inputs,
    the form rules and the record rules: a publish in between never mixes two sets. A form opened before a publish
    gets the ordinary form refusal. Several writes of one unit of work go by the set, and by the agency's fields, as the
    first of them read them: one that archives a field frees the writes of the next.
21. **For the console: one check to call.** `POST /v1/settings/form-rules/check` takes a set of rules, or none for the
    draft, and optionally an entity and a role (`form`). It answers the refusals of decision 19, each condition both as
    a tree (`{ any: [...] }`, `{ all: [...] }`, `{ not: ... }`, `{ read, op, value }`) and as its CEL text, and the form
    of that role with these rules: the conditions as `/v1/meta` serves them, on the fields that both the caller and the
    role read (what else a page needs of the entity, it takes from its own `/v1/meta`). It comes in three steps: the
    kernel's check (refusals, both ways, what differs), then the role's form, then the route. A condition sent may be either
    form. Only the text is stored, so the console builds a tree from its sentence, sends it here and saves the text it
    gets back: the kernel alone reads and writes CEL. The answer also lists the rules added, changed and removed against
    the live set, by rule id, for the page that shows what a publish would change; a note alone changes nothing. The
    call takes the rights of editing settings, reads no stored record and writes nothing.

    `op` is a comparison, `in` a list, `has` a value in the list read, or `yes`; a value may be `{ read }` too. A
    condition that says more than a tree does answers `tree: null` and stays its text. Sample answers are the page's:
    it puts them in the form it was given and the form's own evaluator says what is shown, asked for and locked, so a
    preview and the real form cannot differ. The warnings of an overlay follow with decision 18.
22. **Limits** are declared keys: `forms.agency_rules_max` rules in one entity (50), `forms.expression_max_length`
    for each condition, the alternatives of decision 19, and `forms.agency_rules_max_bytes` for the whole value as JSON
    (64 KiB, as an overlay in ADR 030 decision 6): each write, `/v1/meta` and the check read all of it.

Tests, each with its mutation: the three joins of decision 15, one record per cell (the pack hides and the agency shows;
the pack requires and the agency hides; the pack locks and the agency does not); an empty field both asked for and
locked, on a create and an update; an agency rule kept, cleared and refused; a command that sets a hidden field; a value
the pack locks, never cleared; a pack requirement for one role, never cleared by another's write; a writer who does not
read the ruled field, on an internal one and on an agency's; another agency's rule read by nobody; a role's own rule; a
field of the agency as subject and as condition; the three proofs of decision 19, with a rule beside each that could
just hold; a loop that needs one pack rule and one agency rule; each way of decision 20 to break a rule, with the pack's
rules still on; every writer of the value refused by the check; the shared case file with joined expressions; a tree and
its text read alike, both ways; a create without the ruled field in its list, never refused for it; a field that a pack
rule or an agency rule requires, kept in its form under an overlay entry for everyone and a targeted one, published
before the rule and after it, and gone for a reader the rule does not bind; the entry refused, or warned about, by whom
the rule binds; a required field that no form lays out, warned about; a value past its limit in bytes; a place hidden
from the document, under a targeted overlay entry too, while its data stays behind the same access as before.

## How it is enforced or revisited

- Load: one refusal test per item of decisions 3, 4, 5 (cycles, `clear` under a role) and 10.
- Kernel, on create, update and command: a required field missing, a hidden value cleared, kept and refused, a chain
  of two hidden fields, a read-only change, a role's own rule, a related attribute the caller cannot see, an untouched
  rule leaving an old record editable, a role's hidden field kept through that role's own edit, `field.hidden` for a
  caller without `view_internal`, and another tenant's related record read as null. Each protection has a mutation in
  `tests/mutations.d/kform.yaml`.
- Both evaluators against the shared case file; removing a case's rule in one of them fails its test.
- Revisit if the closed list proves too small for a pack or an agency.
