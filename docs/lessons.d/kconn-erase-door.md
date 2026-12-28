# Findings: kconn/erase-door

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Row k-account-delete.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| erase-8 | Proof that nothing of a person is left would have listed the places to look in, and missed the one nobody thought of | Plant a word in every table the catalogue knows, then search the whole database; compare everyone else's rows before and after | `an_erase_leaves_no_word_of_the_person_and_every_word_of_the_others`, `every_table_of_the_kernel_says_what_an_erase_does_to_it`; mutations `erase-door-*` | 048 | enforced |
| erase-9 | An erase stepped over a message still waiting to leave; its record was deleted, and nothing led to it any more | What hangs on a row is closed in the transaction that takes the row; what a worker holds makes the row wait, never the step pass | `an_erase_waits_for_what_a_worker_holds`; mutations `erase-door-closes-what-waits`, `erase-door-waits-for-a-worker` | 048 | enforced |
| erase-10 | The proof read what should stay from the code it was proving, so a forgotten field counted as "said to stay" | A test takes its expectation from the declaration (the pack's file), never from what the code under test computed | mutations `erase-door-clear-left-out`, `erase-door-label-of-a-ref` | 048 | enforced |
| erase-32 | The state of a message was asked where the page is chosen, not of the row being changed: a worker that took it in between lost its words | A condition that protects a row stands in the statement's own `WHERE`: after a wait Postgres asks only that again. Its test holds the row in a second session and commits while the statement waits | `a_message_a_worker_takes_meanwhile_keeps_its_words`; mutations `erase-door-asks-the-row-it-changes`, `erase-door-by-person-leaves-a-workers`, `erase-door-by-record-leaves-a-workers`, `erase-door-leaves-a-job-at-work`, `erase-door-waits-while-one-is-asked-about` | 048 | enforced |
