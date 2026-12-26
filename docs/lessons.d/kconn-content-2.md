# Findings: kconn/content-2

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Row c-learning-content, part 2: the button. Mutations in `tests/mutations.d/adapter-content-button.yaml`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| content-3 | The existing link action fetches its link when the page is shown: a link of one minute is dead by the time it is clicked | A page asks whether there is a link when it is shown, and for the link at the click, each time | `spikes/s4-ui/test/e2e/link-at-click.spec.ts`; mutations `ui-content-link-at-click`, `ui-content-button-offered` | 043 | enforced |
| content-4 | "Starts with one slash" was taken for "a page of this server": a browser drops a tab or a line break, so `/<tab>/host` is another host | A URL is judged after it is parsed, by its origin, never by its text | `spikes/s4-ui/test/unit/link-at-click.test.ts`; mutation `ui-content-own-path` | 043 | enforced |
