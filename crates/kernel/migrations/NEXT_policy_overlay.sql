-- A tenant's policies as an addition to the pack's set (ADR 004, k-policy-overlay). `kind` says what a row is:
-- `replace`, a whole set as every row written so far, so the default keeps their meaning (a row an older binary
-- writes during the rollout too); `add`, an overlay of structured `grants`, compiled from
-- `grants` at run time (`source` stays empty, so an older binary reads an empty set). Expand only: no row
-- is rewritten. Own-schema placements: 9999 adds both columns.
ALTER TABLE access_policies
  ADD COLUMN IF NOT EXISTS kind text NOT NULL DEFAULT 'replace',
  ADD COLUMN IF NOT EXISTS grants jsonb;
