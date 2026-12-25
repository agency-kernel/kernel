-- The roles on a session are a closed list with its words (k-participation-role-labels). A series took any role for its
-- people until now: should a row hold another one, this stops here, names the constraint and changes nothing; put that
-- row right by hand first. Own-schema placements get the constraint from kernel_create_tenant_schema, which follows
-- public (9999 runs it for every placement).
ALTER TABLE participations DROP CONSTRAINT IF EXISTS participations_role_check;
ALTER TABLE participations ADD CONSTRAINT participations_role_check
  CHECK (role IN ('beneficiary', 'provider', 'organiser', 'observer'));
