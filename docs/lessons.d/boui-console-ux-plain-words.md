# Findings: boui/console-ux-plain-words

Same columns as [lessons.md](../lessons.md). Plain words on every agency page (row bo-ux-plain-words).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| boui-15 | Agency pages spoke the platform's words (pack, tenant, draft, shadow, token, ceiling) and showed raw keys beside every setting, module and colour | Agency strings say agency, standard setting, not live yet, test mode, emergency stop; a key or id only support needs sits under Details | plain-words.spec.ts: every agency string in en and fr, and every agency page's visible text | | done |
| boui-16 | A page-only check missed a word shown in one state only (a badge with no change on the page, an empty list), and ids without a dot (`session_reminder`) | Check the strings themselves as well as the pages, and match both dotted keys and snake_case ids | plain-words.spec.ts "every agency string … says it in plain words" | | done |
| boui-18 | The review page still showed module and automation ids and setting keys in its rows and checks, and the plain-words test never met them: it seeded one number in range (review of bo-ux-plain-words) | A test that reads pages for words seeds every kind of row a page shows only on demand (a paused automation, a module off, a number out of range, a failing colour) | plain-words.spec.ts seeds all four | | done |
