# Lessons from boui/console-agency-activity

| # | Rule | Check | Status |
|---|---|---|---|
| boui-43 | Server-written text is held to the same plain-words rule as the console's own: a reason the platform wrote (`Changed: <keys>`) names raw keys, so it shows as words ("None given: the platform wrote one") with its text under Details. The plain-words page check found it; the platform page's tests had not, since no test walked the platform pages for raw keys. | `plain-words.spec.ts` agency pages in en and fr; showing the reason raw fails 2 | new |
| boui-44 | A page part placed beside a page body is placed inside it: one body per page is what the shell check counts, and a second table that loads late made it pass or fail by timing. | `shell.spec.ts` every page at each width, run twice in the full suite: 193/193 both times | new |
