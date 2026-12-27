# Findings: kmod/match-items

Same columns as [lessons.md](../lessons.md). k-match-compatibility, subjects part 1: the reads the rule needs (ADR 022).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kmod-match-items-1 | A rule over a person's subjects needs the subjects' own fields (kinds, parent), not only their ids; a side's item list read empty would silently pass or fail every rule over it | A matcher's `person.items` reads the named ref lists with the person, as the matching principal; settings that are not bools reach the rules through `params`. A manifest refuses an item field that is not a json field of the person, a name that shadows a person field (`updated_at` included), an unknown entity, an undeclared param key and a side named `params` | `matcher_compatibility_refusals_at_load` | 022 | enforced |
| kmod-match-items-2 | Review of #75 round 1: the items of all candidates went in one filter, so more than 100 distinct subjects among them answered 422 (filter cap) and more than 250 answered 500 (list cap), with every rule that reads them off | Ids are read in parts of `records.filter_max_values`, each with a limit of its own length (one row per id) | `many_subjects_are_read_in_parts`; mutation `match-subjects-in-parts` | 022 | enforced |
| kmod-match-items-3 | Pre-review: the NEXT_ migration added `kinds` without the CHECK the generated schema has, so a deployed database would take any json there | A migration that adds a column copies the generated column definition, CHECK included (as 0014 for `modes`) | kernel `migrations_build_the_generated_schema` | 022 | enforced |
| kmod-match-items-4 | Pre-review: a key read only through `compatibility.params` looked unread to the registry fitness check | registry_fitness knows `via_params` | `crates/kernel/tests/registry_fitness.rs` | 022 | enforced |
