# Findings: kvid/k-call-rating-page

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Mutations are entries of `tests/mutations.d/ui-video-livekit.yaml` (`scripts/mutate.sh --only <id>`); each was
run on this branch: its test passed unmutated and failed with the protection removed, with the assertion named in
`fails_with`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kcr-2 | The call page must ask how the call went only of the people the server names, once, and keep what they chose (row k-call-rating, page part): a page that asks everyone, asks again after every call, sends other stars than the ones clicked or drops "Not now" makes the server's once-per-person rule and its numbers worthless | The page reads `room.rating` from the join answer (true only; never for a watcher, whatever the room says) and asks, after hanging up only, the person whose call asked: five stars or "Not now", each one answer, sent once with what was chosen (`stars` 1 to 5, or null). Then thanks, and not again on that page. A failure says so and may be sent again; an answer the server already has (409) is thanked, not asked again | `video-call-rating.spec.ts` (asked after the call, nothing sent during it, the stars clicked are the stars sent, thanks and not asked again, not on the next call either; "Not now" sent as null; not asked without `rating`; a failure said and sent again, a 409 thanked; a watcher never asked), unit `rating (row k-call-rating)`; mutations `kcr-page-only-when-asked`, `kcr-page-watcher-not-asked`, `kcr-page-the-stars-chosen`, `kcr-page-not-now-sent`, `kcr-page-asked-once`, `kcr-page-failure-said`, `kcr-page-already-rated-thanked`, `kcr-page-only-the-held-call` | 010 | enforced |

Known limit (review rev7 #196, point 3): a person who leaves the call from the small window on another page is not
asked; back on the call page, the page starts again at the device test and does not ask either. The report prompt
behaves the same way on main. Such a person is asked after their next join, while the server's window is open.
