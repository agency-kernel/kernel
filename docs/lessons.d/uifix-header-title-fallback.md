# Findings: uifix/header-title-fallback

Same columns as [lessons.md](../lessons.md). NIT on G40 (#112): a page header given `title_fallback` without `title_from`
showed the fallback in place of its title.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| uifix-htf-1 | `title_fallback` only means something next to `title_from`, but the validator accepted it alone; the runtime must keep showing the fallback without a binding (compile prunes a binding the principal may not read), so a lone fallback replaced the written title for everyone | A prop that only has a meaning next to another is refused alone at validation, when the runtime cannot tell "never written" from "pruned for this principal" (`ui.page_header.title_fallback_unbound`) | `spikes/s4-ui/test/unit/header-greeting.test.ts` ("G40 A FALLBACK NEEDS A BINDING"); `tests/mutations.d/ui-header-greeting.yaml` (`ui-header-greeting-fallback-unbound`) | - | enforced |
