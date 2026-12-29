-- f-self-signup (open at once): the requester's names, for the person an opened request creates. Expand only.
ALTER TABLE signups ADD COLUMN IF NOT EXISTS first_name text;
ALTER TABLE signups ADD COLUMN IF NOT EXISTS last_name text;
