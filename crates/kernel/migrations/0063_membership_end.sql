-- When a membership ends (k-access-end, membership.yaml `ends_at`): null for none. From then on the kernel counts it
-- for no right and no address (`principal::live!`). Own-schema placements: 9999 adds the column.
ALTER TABLE memberships ADD COLUMN IF NOT EXISTS ends_at timestamptz;
