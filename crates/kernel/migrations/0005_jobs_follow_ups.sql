-- Durable jobs, follow-ups (docs/automations.md): module timer jobs (kind `timer`, run by the module that declares
-- the job kind, carrying no automation version) and jobs held while their flow is paused (state `held`, never
-- claimed; resuming makes them `pending` again). Own-schema copies get the constraints from the placement upgrade.
ALTER TABLE jobs DROP CONSTRAINT IF EXISTS jobs_state_check;
ALTER TABLE jobs ADD CONSTRAINT jobs_state_check
  CHECK (state IN ('pending', 'running', 'held', 'done', 'skipped', 'dead'));
ALTER TABLE jobs DROP CONSTRAINT IF EXISTS jobs_kind_check;
ALTER TABLE jobs ADD CONSTRAINT jobs_kind_check CHECK (kind IN ('run', 'fanout', 'timer'));
-- An automation job runs a declared version (1 or more); a timer job has none (0).
ALTER TABLE jobs DROP CONSTRAINT IF EXISTS jobs_version_check;
ALTER TABLE jobs ADD CONSTRAINT jobs_version_check CHECK ((kind = 'timer') = (version = 0) AND version >= 0);
