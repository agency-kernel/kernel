# Findings: kv/calendar-views

Same columns as [lessons.md](../lessons.md). Lane KV: the records calendar's views.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kv-5 | The calendar schema took a `day` view, but the records calendar drew only month, week and agenda and dropped `day` without a word | The records calendar draws every view its schema takes for it: month, week, day and agenda, switched in its toolbar. The day view shows one day with its items in time order (empty: the empty notice), its full date as the title, and steps a day at a time; where it is offered, a month or week cell's date opens that day | `spikes/s4-ui/test/unit/calendar-views.test.ts`, `test/e2e/calendar-views.spec.ts` (mutations `kv-calendar-day-days`, `kv-calendar-day-step`) | 012 | enforced (web renderer); native still draws the preloaded agenda/week lists |
| kv-6 | A calendar always opened on its first view; a tenant whose product opens on the week had to reorder the toolbar | `view` names the view a calendar opens on, when it is offered at the size class; absent or not offered, the first offered view, as before | `test/unit/calendar-views.test.ts`, `test/e2e/calendar-views.spec.ts` (mutation `kv-calendar-view-offered`) | 012 | enforced (renderers); `view` joins the calendar schema through lane UIFIX |
