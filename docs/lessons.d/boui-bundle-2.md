# Findings: boui/bundle-2

Same columns as [lessons.md](../lessons.md). Small follow-ups from the reviews of the change bar and plain words.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| boui-19 | A left-out mark outlived its change: undone in Settings and changed again, the setting was hidden from the review page under "1 change left out" (review #64) | A mark kept beside a draft key goes when the key leaves the draft | changebar.spec.ts "a change undone takes its left-out mark with it" | | done |
| boui-20 | Two protections had no test that could fail: storing the left-out list (it also lives in the app's root) and naming schemes (ids are neither dotted nor snake_case) (reviews #64, #65) | A storage test reloads the page; a wording test asserts the text, not only the absence of key shapes | changebar.spec.ts reload in "the way back"; publish.spec.ts contrast names | | done |
