# Lessons from kmob/access-closed-page

Same columns as [lessons.md](../lessons.md).

| Id | Finding | Rule | Check | Status |
|---|---|---|---|---|
| kmob-20 | p-access-closed-page: a person whose access ended still opened the app and met its error state on every page (the kernel answers each of their calls 403 `identity.access_closed`), with no way to understand it or leave. | The apps read the closed-access refusal from every call of the records api (`onAccessClosed`) and then show one page that says so, with Sign out only, on web and the phone app; no other refusal shows it, and nothing of the app is drawn behind it. | `test/unit/access-closed.test.ts`, `test/e2e/access-closed.spec.ts`, and against the real kernel `test/live/access-closed.spec.ts` (seed-closed.json: a suspended guardian, an archived tutor, an active tutor); mutations `kmob-closed-*` | active |
