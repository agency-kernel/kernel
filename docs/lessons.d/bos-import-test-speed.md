# Findings: bos/import-test-speed (CEL parsed once per source)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| celparse-1 | The import test of 500 rows took 122 s, and the slowest test is the floor of its CI shard. Stacks sampled with gdb every few seconds showed 16 of 25 samples in the CEL parser: every write parsed the pack's same rules again (`Program::compile` and `manifest::cel::parse`, for each row) | Before cutting what a slow test proves, sample where its time goes. An expression written once is parsed once, keyed by its text and bounded in count; a refusal is never kept, since its error text can be far larger than its source (review #144). Four places still compile each time and are left for a later branch: automations `holds_with`, mod-matching `cel.rs`, mod-occurrences `derived.rs`, mod-onboarding `lib.rs` | The test now takes 51 s; `parse_tests` holds the bound (mutations `bos-cel-parsed-kept`, `bos-cel-parsed-bounded` and `bos-cel-refusal-not-kept`); a test's time is still read by hand | 015 | partial |
