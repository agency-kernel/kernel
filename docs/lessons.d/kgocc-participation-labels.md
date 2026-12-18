# Findings: kgocc/participation-labels

Same columns as [lessons.md](../lessons.md). A participation names its party and its session (G130).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgocc-participation-labels-1 | A list of participations needs the session's start, a field of the target, not its display; a lookup that may show any field could show one the reader is masked from | A lookup's `field` shows that field of the target in place of its display, read under the reader's own view of the target like the display (no row: null); only a plain field, never internal or json, checked at load; an instant reads as RFC 3339 text in UTC | `crates/manifest/src/tests.rs` `a_lookup_matches_and_shows_no_internal_field`; `planning_server.rs` `participations_name_their_party_and_session`; mutations `lookup-field-not-internal`, `lookup-field-not-json`, `lookup-field-shown` | 004 | enforced |
