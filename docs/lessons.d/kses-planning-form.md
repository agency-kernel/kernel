# Findings: kses/planning-form (k-planning-form-checks, parts 1 and 2)

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Tests in `spikes/s4-ui/test/unit/planning-form.test.ts` and, for what a press or a search does, in
`test/e2e/session-create.spec.ts` (by hand); mutations in `tests/mutations.d/kses.yaml`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| pform-1 | The preview of a new session answered the tutor's and the learner's availability and the room's seats, and no screen showed them | What a preview answers beside refusing is declared with the call (`checks`: each state and its tone) and told at its input, or above the form where the page fixes that input. It never stops the save, and a state the server adds has no place until it has a tone and words in each language | the G-PCB-13 tests, which read the states from the server's source | - | enforced for one session; a series' preview answers no checks |
| pform-2 | The planning form could not say what a session is about, though the route took it | A call's `list` input picks several records of a source and sends their ids. An input the write should have is `expected`: the form warns while it is empty and saves all the same, since the route does not ask for it | the G-PCB-14 tests | - | enforced |
| pform-4 | A reviewer broke the native list's press, its search and what it keeps, and the web's name per language, and every test stayed green: the tests drew the form and read its labels, or tested the helper alone | A control is tested by using it: press it and read what is sent. A claim about both renderers has a test on each | the two browser tests, mutations `planning-native-list-*`, `planning-label-*`, `planning-web-fixed-note` | - | enforced by hand (the S4 browser tests are not in CI) |
