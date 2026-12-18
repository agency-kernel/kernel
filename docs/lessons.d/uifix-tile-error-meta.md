# Findings: uifix/tile-error-meta

Same columns as [lessons.md](../lessons.md). NIT on G37 (#113): a tile's refused read showed the general error text
where a detail or a form showed the pack's own text for that reason.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| uifix-tem-1 | The web and native tiles drew their error state without metadata, so a pack's `reason.*` text never reached them; most tiles read a page data entry (`source`), which names no query of its own | Every block that draws a read's error passes the metadata of the entity it reads; a block bound to a page data entry finds its query through that entry (`bindingQuery`) | `spikes/s4-ui/test/e2e/block-states.spec.ts` ("a tile whose page data read is refused", web and native); `test/unit/native-blocks.test.ts`; `tests/mutations.d/ui-tile-error-meta.yaml` | - | enforced |
