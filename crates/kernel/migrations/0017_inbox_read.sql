-- The inbox read mark (back office lane KD6, D19: crates/kernel/src/inbox.rs): `deliveries.read_at`, which only the
-- message's owner sets through `/v1/inbox/{id}/read` and clears through `/unread`; NULL is unread. Expand only: one
-- nullable column. Deliveries is a plain table, so 9999 gives own-schema placements the column. The inbox reads the
-- existing index deliveries_sent_to (tenant_id, reached_id, channel, sent_at).
ALTER TABLE deliveries ADD COLUMN IF NOT EXISTS read_at timestamptz;
