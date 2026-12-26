# Findings: boui/bo-popup-rules

Same columns as [lessons.md](../lessons.md).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| boui-55 | A new popup took the first free `popup_<n>` in the draft: after one was removed, the next got its id, and people who had closed the old one never saw the new (marks are kept by id) | An id the server keeps marks or history under is never made from what the draft holds now: it is new each time (random), and a removed item takes its texts with it | popups.spec.ts `a removed popup takes its words...`; hand mutation "id reused" | 036 | done |
| boui-56 | The page let a blocking banner, and "until read" without the read button, be saved; the server refused both only at publish, with a code | Each refusal of the server that a control can now produce is mirrored on the page, by a choice not offered or a problem in words; checked by publishing what the page sends on the seeded server | popups.spec.ts (need_ack_until, banner); a probe published three page-shaped drafts (200) | 036 | done |
| boui-58 | The first pass's snooze fix looked for `snooze` on a button, where the server never puts it (it is the popup's `snooze: { hours, max }`), and its test used that impossible shape; and "until read" asked for the read button even when a `when` condition ends the popup, which the server takes | A fix for a server rule is written from the server's own types (crates/manifest/src/popups.rs), and its test fixture is a document the server accepts at save | popups.spec.ts blocking test (popup-level snooze), `until read needs no read button when a condition ends it`; hand mutations caught | 036 | done |
