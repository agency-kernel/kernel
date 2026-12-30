-- The work of an erase (ADR 048 point 8): when a worker looks at the request again, and how many rows it emptied.
ALTER TABLE erasures ADD COLUMN IF NOT EXISTS next_at timestamptz;
ALTER TABLE erasures ADD COLUMN IF NOT EXISTS emptied int8;
