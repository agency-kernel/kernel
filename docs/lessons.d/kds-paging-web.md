# Findings: lane K-DS (kds/paging-web, ds-paging-web)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kds-pw-2 | What a person types in a search is often a name, and an address is copied, bookmarked and kept in the browser's history | The search and every filter value the page did not offer itself stay in the tab's history entry (`history.state`), never in the address | `test/unit/list-address.test.ts` "WHAT IS TYPED IS NOT IN THE ADDRESS", "TYPED TEXT IN A PANEL" | - | enforced |
| kds-pw-3 | A page asking for more rows than `api.page_size_max` got fewer than it counted on and skipped the rest between two pages | The server gives the largest page with the entity's meta (`paging`), and no list asks for more | `test/e2e/list-paging.spec.ts` "A PAGE'S OWN SIZE NEVER PASSES THE LARGEST"; `crates/server/tests/settings.rs` "NO PAGE SIZE ABOVE THE LARGEST PAGE" | - | enforced |
| kds-pw-4 | A `disabled` Next button loses the keyboard's focus as the reader reaches the last page | A pager's Previous and Next are `aria-disabled` at the ends and stay in the tab order | `test/e2e/list-paging.spec.ts` "THE LAST PAGE KEEPS THE FOCUS" | - | enforced |
