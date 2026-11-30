# Findings: kd4/post-it

Same columns as [lessons.md](../lessons.md). Post-its (`packs/tutoring/blueprints/post_it.yaml`, D17): a member's
personal notes on the generic records edge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| pi-1 | A personal note is visible to staff by default if a policy keys on site or role, and a note written "for" someone lands in their list | The note names its author (`owner_id`), given at create and not updatable; one policy permits view, edit and create only when `resource.owner == principal`, with no role or site condition, so staff of the site or the agency, a delegate and another agency read it like an unknown id and nobody writes in someone else's name; the timer's blanket read is forbidden on it | `crates/server/tests/post_it.rs` `only_the_author_reads_and_writes_a_note`, `a_note_is_written_in_ones_own_name_only`; mutations `post-it-owner-reads`, `post-it-owner-creates`, `post-it-owner-fixed` | 004 | enforced |
