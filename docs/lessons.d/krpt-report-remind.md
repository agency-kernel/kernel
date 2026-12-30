# Findings: krpt/report-remind (staff ask for a report, not twice in a row)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| rpr-13 | A pause written as a guard over an instant refused the first reminder: a guard that names an instant with no value never holds | A command that may not run twice in a row on a record says so (`not_again`): counted from the instant it stamps itself, by an agency's setting, at the write and in the row's flag alike; a record it never ran on is free. What staff do about an author is hidden from the family like a return: the date is internal, and so are the command and the automation that follows it in the history | `staff_remind_an_author_and_not_twice_in_a_row`, `a_commands_pause_is_its_own_stamp_and_a_declared_number`, `families_read_validated_sections_without_internal_fields`, `a_run_after_a_hidden_command_only_tells_people_the_record_hides`; mutations `command-pause*`, `report-remind*`, `hidden-command-run*` | 004 | enforced |
