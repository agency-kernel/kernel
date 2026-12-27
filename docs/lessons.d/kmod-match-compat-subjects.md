# Findings: kmod/match-compat-subjects

Same columns as [lessons.md](../lessons.md). k-match-compatibility, subjects part 2: the rule (ADR 022). Part 1 is
`kmod-match-items.md`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kmod-match-compat-subjects-1 | A rule over a person's subjects needs the subjects' own fields (kinds, parent), not only their ids | The rule judges the subjects' kinds and parents in CEL, over the lists `person.items` reads (part 1, `kmod-match-items-1`); its one text setting reaches it through `params` | `crates/server/tests/matching.rs` `subjects_follow_the_kind_table` (one assertion per pupil and provider); mutations `match-subjects-*` | 022 | enforced |
| kmod-match-compat-subjects-4 | Pre-review: a key read only through `compatibility.params` looked unread to the registry fitness check; the table test left four branches of the rule unreached; an item named `updated_at` would have shadowed the record's own | registry_fitness knows `via_params`; one table cell per branch (a pupil under the provider's subject, the same unknown subject, no kind ticked, the other way through `of`); an item name is refused against every record field the rules see | `config_keys_are_declared_and_consumed`; `subjects_follow_the_kind_table`; mutations `match-subjects-beneficiary-unknown`, `-no-kind-ticked`, `-same-subject`, `-pupil-under-provider`; `matcher_compatibility_refusals_at_load` | 022 | enforced |
| kmod-match-compat-subjects-5 | Found while proving a mutation: the CEL interpreter panics ("not yet implemented: Support Null") on a macro such as `.all` over a null list, and the request dies with it | A pack rule never runs a list macro on a value that may be null: guard it (`x != null && x.all(...)`), as the subject rule's kind path now does. Open: a load-time or run-time guard in the engine, so a pack cannot reach the panic | none yet (the subject rule's guard: `subjects_follow_the_kind_table`) | 022 | open |
