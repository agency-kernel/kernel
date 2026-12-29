# 046. A field that starts from, or follows, a related record

- **Status:** proposed
- **Date:** 2026-12-22

## Context

A child's address is the guardian's while they live together. When they move, both change; when the child moves out, the
address stays and becomes the child's own to edit. A person's billing address starts as their postal one.

What exists: `create.copy` (one copy from a fixed parent, at creation, G30); `fill` (ADR 035: a copy made when a choice
changes, then a snapshot); label columns (H8: a live copy, never editable); field cascades (step 8: written with the
caller's own rights, so a person who may not edit the related record cannot save). None says "the same while a condition
holds, its own otherwise".

The risks: a copy that shows its readers what the source hides from them; a form that locks a field the server lets
through; a source changed while its followers keep the old value; a save refused because of a record its writer cannot
see; and a chain of followers that never ends.

## Decision

1. **Declared on the blueprint that holds the copy**, checked at load, served to every form.
   ```yaml
   follows:
     - id: home
       from: guardian                 # a relation of this blueprint by a `ref`; left out: this record's own fields
       when: { kind: learner }        # who follows: fixed values of one options field
       source: { kind: guardian }     # who is followed
       while: "record.lives_with_guardian == true"
       fields: { address_line: address_line, postal_code: postal_code, city: city }   # this field: the source's
   ```
   The link is an ordinary reference that may change: a child can have another guardian one day. (The tutoring pack
   links the two through memberships today; the entry above needs a `guardian_id` on the child.)
2. **With `while`, the fields are the source's as long as it holds.** On every write of the record the server sets
   them, after `fill` and before the form rules (ADR 033), whose conditions so read the copied values. A person who
   sends another value is refused with `form.field_read_only` (409), as for `read_only`. **An unchanged value is no
   change**: sending back what the record stores passes, even where the source has moved on. No linked record, or one
   that is not what `source` says: nothing to follow, the fields are the record's own.
   When `while` stops holding, the values stay and may be edited. The server never empties them.
3. **Without `while`, it is a start value**: written on a create that leaves the field out, never again. A value sent
   wins. Decision 7 holds for it too.
4. **Followers move with their source.** A write that changes a source field updates, in the same transaction, the
   records that follow it, each where its own entry holds. The kernel writes them, not the person: a guardian who may
   not edit the child's record still saves their own address. Each follower gets a new `updated_at`, so a form open on
   it is stale, never overwritten.
   - **Who learns of it:** the readers of the follower, never the writer of the source. The trail entry (`follow`, with
     the cause and actor of the write) is on the follower and is read under its view, and hidden like any write of an
     internal field when the copy is internal (ADR 004). The source's answer, preview, trail and events do not say that
     a record follows it, nor how many.
   - **The limit is asked of the follower.** A record that would be one too many (`forms.followers_max`, declared key,
     100) is refused with `form.too_many_followers` when it starts to follow, to a writer who chose that source.
   - **The source's own write is never refused because of its followers**; decision 8 is what makes that true.
   - **A follower that takes no writes is left as it is**: archived, in a state its lifecycle locks, or of a module that
     is off. It is not an error and nobody is told. Its next ordinary write brings it up to date, by decisions 2 and 7.
   - **It is a change like any other for the follower**: its own event goes out, and its automations and messages run,
     one level deeper than the write that caused it, so `automations.max_chain_depth` bounds them. A pack that wants
     none asks for `!(has(event.cascade) && event.cascade == 'follow')` in the condition.
5. **A record is a source or a follower, never both.** Two blueprints, or two fields of one record: load refuses a
   source field that follows something itself. Two records of the same blueprint, as here: `when` and `source` are
   required and must give the same options field different values, so no record is on both sides and there is no chain
   and no loop. A record that changes kind changes side by that write: a guardian no more, it is followed no more, and
   its followers keep their values; a guardian again, it is followed again from its next change. Nothing is refused, so
   nobody learns that it has any.
6. **`while` reads the record's own stored fields and nothing else**: no `related`, no `settings`, no `now` or `today`,
   no field the entry writes, no target. It gives the same answer whoever saves, and changes only by a write of this
   record. The language, limits and load checks are ADR 033's. One difference: an expression that fails counts as
   **false** here. A failed read must not replace a person's own value.
7. **No writer brings in a value they may not read.** The kernel reads the source, so what is stored never depends on
   who saves; but a write by a person never shows them more than they could open.
   - A write that makes a record **start** to follow (it sets the reference, turns `while` on, or changes the kind)
     needs the writer to see the source, with every followed field of it unmasked. If not, it is refused at the
     reference with `field.ref_not_found`, the answer for an unknown id. This is asked before the kernel looks at what
     the record is: the answer does not tell that it is of another kind either. Turning `while` **off** needs no such
     sight: whoever may edit the child may stop it.
   - Any **other** write by someone without that sight leaves the stored copy as it is. If it differs from the source
     (an old record, one brought back from the archive), it stays so until the source changes or someone who sees the
     source saves. Their answer comes from the record they write alone: it follows, so another value is refused, even
     where the source has gone or is no longer of the kind that is followed. They could not know, so they are not told.
   - A refusal of another value (decision 2) says that the field follows, which the metadata says already, and never the
     source's value. Where the field itself is hidden from the writer, the mask answers first (`field.hidden`).
   - No source field is internal on its blueprint (ADR 004), unless the copy is internal too.
   - The readers of the copy are the readers of the record that holds it, for as long as it follows: they read the
     guardian's new address too. That is the pack's choice, said here once. After a separation the answer is to turn
     `while` off, and the values then stand still.

   This is a reading of its own, not `read: kernel`, which stays what it is: for a parent link that nothing rewrites
   (`kernel_read_relations_are_fixed_parent_links` is unchanged). Here the link may change, and what replaces that
   wall is the first point above, asked again on each start, and that the kernel reads only the fields in `fields`.
8. **A follower can always take the value**, or load refuses the entry:
   - never followed: the id, a reference, the lifecycle field, an access attribute, a kernel-owned field, a field fixed
     at creation, a field of another `follows`, `fill` or `create.copy`, or one that a lock names;
   - never followed: a field that must be unique, by its blueprint or by `person.unique_contacts` (`email`, `phone`);
   - never followed: a field that a form rule may hide, clear or require;
   - never followed: a field that the list of another one depends on (`source.depends`), or an overlap rule reads;
   - both sides are plain values: no list, no document, no file, no id. A connector's `fill` is not in the way: the
     server takes what the form sends;
   - an index finds the followers by their link;
   - types and limits fit: the copy takes every value the source may hold, and a required copy needs a required source;
   - a record rule may read a followed field only where both sides are the same blueprint and every field the rule reads
     is followed under its own name (`postal_code` and its number of digits). The rule judged the value on the source;
     the kernel does not ask it again of the copy. For a writer without sight of the source that holds whatever the
     source is or holds by now: their write leaves the copy as it was, and a rule that failed would tell them.
   - an automation runs on a change of a followed field only where no other field of the entry is internal: they are
     written together, so its run would tell when the hidden one moved.
9. **Two saves at once.** The source is locked before its followers, always: a write of a record that has an entry
   locks the source `FOR SHARE` first, then its own row; a write of a source has its own row, then takes the followers
   in id order. Whichever comes second reads what the first wrote. A link that changed in between is the ordinary
   version conflict. The limit of decision 4 is counted, not locked: two records that start at the same moment may
   end one past it, which costs one more row to write and refuses nobody later.
10. **Served.** `/v1/meta` gives each such field `follows: { from, field, while, when, source }`, to who sees the field.
    The form shows the source's value and locks the field while the condition holds, and unlocks it as the person types.
    **Where the source is hidden from them**, the form shows the stored copy and says that it follows another record,
    without naming it. A yes/no field, answered or not, is locked where another answer would make the record start to
    follow. Any other field `while` or `when` reads stays open, since most of its values start nothing: the preview
    refuses the one that does (decision 7).

## Alternatives considered

- **The form copies the value:** any other client, an import or a later change of the source would leave them apart.
- **A field cascade with a condition:** written with the caller's rights, so it refuses the guardian's own save, and
  the refusal tells that there is a record they cannot see.
- **`read: kernel` on the link:** it holds only where nothing rewrites the link, and a child's guardian can change.
- **A record that follows cannot be followed, refused at the write:** the refusal tells its writer that a record
  they may not see follows it.
- **A label column:** always the source's; it cannot become the record's own when the condition stops.
- **Followers updated by a job:** the two differ for a moment, and a failed job leaves them apart unseen.
- **`fill` with a lock:** `fill` answers a choice and stays a snapshot by decision (ADR 035); one word with two
  meanings would have to say each time which one holds.

## Consequences

- One more key in the blueprint format, one in `/v1/meta` (additive, a contract change), one trail action, one reason,
  one configuration key.
- A write of a source costs one indexed read per entry that follows it, only when a followed field changed.
- Turning a `follows` on does not rewrite old records: they follow from their next write or their source's.

## How it is enforced or revisited

- Load refuses each invalid declaration of decisions 5 to 8, one test each.
- Kernel tests, each with a mutation: a different value refused while it holds, an unchanged one accepted, any accepted
  when it does not; the followers updated, only those whose entry holds, only this tenant's; a source writer without
  rights on the follower saves, and their answer, preview and trail say nothing of it; the follower's entry is hidden
  from who may not see an internal copy; **turning `while` on without sight of the source answers as an unknown id, in a
  write and in a preview, and stores nothing**; another write without that sight changes no stored copy; a change of
  kind ends the following and says nothing; an archived follower is left alone; a failed `while` keeps the person's
  value; the limit, on the follower's write only; a start and a source's change at the same moment end with equal
  values, whichever is first, and no deadlock; the automations of a follower stop at the depth limit.
- Revisit when a chain is needed (a record that is followed and follows), or a copy from a list of related records.
