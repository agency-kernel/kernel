# Findings: kgap/feedback-tutor-message-only

Same columns as [lessons.md](../lessons.md). Lane K-GAP, k-feedback-tutor-message-only.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgap-feedback-tutor-message-only-1 | The session's tutor read every answer of a pupil's complete feedback, ratings included. The product shows a tutor only the message addressed to them. | When one reader of a record may see only part of it, the other fields are `internal` and every other reader gets `view_internal` in its own permit (written apart from its `view` permit, so each mutation of a view rule still names one place). Filters and sorts on those fields then see nulls for that reader. | `crates/server/tests/session_feedback.rs` the_tutor_reads_only_the_message_to_them (read, filter, sort; staff, pupil and guardian read every answer); mutations kgap-feedback-tutor-internal, -filter-oracle, -sort-oracle, kgap-feedback-manager-internal | 004 | enforced |
