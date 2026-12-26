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
- Not here: rules written by a tenant (they need the config draft and may only narrow), start values copied from
  another record (k-form-prefill-lock), repeated groups, whole-form variants, and onboarding steps skipped when all
  their fields are hidden (a change of ADR 032's module).

## How it is enforced or revisited

- Load: one refusal test per item of decisions 3, 4, 5 (cycles, `clear` under a role) and 10.
- Kernel, on create, update and command: a required field missing, a hidden value cleared, kept and refused, a chain
  of two hidden fields, a read-only change, a role's own rule, a related attribute the caller cannot see, an untouched
  rule leaving an old record editable, a role's hidden field kept through that role's own edit, `field.hidden` for a
  caller without `view_internal`, and another tenant's related record read as null. Each protection has a mutation in
  `tests/mutations.d/kform.yaml`.
- Both evaluators against the shared case file; removing a case's rule in one of them fails its test.
- Revisit when tenants write rules themselves, or if the closed list proves too small for a pack.
