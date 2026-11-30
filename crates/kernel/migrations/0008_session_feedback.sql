-- Session feedback (packs/tutoring/blueprints/session_feedback.yaml, G13): a pupil's ratings of one session, one row
-- per pupil and session. A new tenant table, as the generator writes it (crates/kernel/generated/tenant_tables.sql),
-- protected like every tenant table; own-schema placements get it from kernel_create_tenant_schema, replaced with
-- the body the generator now writes (9999 runs it for every placement after each migration).
CREATE TABLE IF NOT EXISTS session_feedback (
  tenant_id uuid NOT NULL,
  id uuid NOT NULL,
  occurrence_id uuid NOT NULL,
  site_id uuid NOT NULL,
  provider_id uuid NOT NULL,
  beneficiary_id uuid NOT NULL,
  status text NOT NULL,
  rating_overall int8 CHECK (rating_overall BETWEEN 1 AND 5),
  rating_manner int8 CHECK (rating_manner BETWEEN 1 AND 5),
  rating_clarity int8 CHECK (rating_clarity BETWEEN 1 AND 5),
  rating_exercises int8 CHECK (rating_exercises BETWEEN 1 AND 5),
  appreciation text CHECK (appreciation IN ('exercises', 'reading', 'discussion', 'presentation', 'other')),
  message_to_provider text,
  created_at timestamptz NOT NULL DEFAULT now(),
  completed_at timestamptz,
  version int8 NOT NULL DEFAULT 1,
  updated_at timestamptz NOT NULL DEFAULT now(),
  CONSTRAINT session_feedback_status_values CHECK (status IN ('draft', 'complete')),
  PRIMARY KEY (tenant_id, id)
);
CREATE UNIQUE INDEX IF NOT EXISTS session_feedback_once ON session_feedback (tenant_id, occurrence_id, beneficiary_id);
CREATE INDEX IF NOT EXISTS session_feedback_provider ON session_feedback (tenant_id, provider_id, created_at);
CREATE INDEX IF NOT EXISTS session_feedback_site ON session_feedback (tenant_id, site_id, created_at);
CREATE INDEX IF NOT EXISTS session_feedback_beneficiary ON session_feedback (tenant_id, beneficiary_id, created_at);
SELECT kernel_protect('session_feedback');

-- Own-schema placement: the same tenant tables in a schema of their own, same policy. The router sets
-- search_path transaction-locally, so the kernel's unqualified queries land here. Idempotent: it also
-- upgrades an existing schema (missing tables and indexes, CHECK constraints as in public), and
-- 9999_placement_schemas.sql runs it for every placement schema after each migration.
CREATE OR REPLACE FUNCTION kernel_create_tenant_schema(s text) RETURNS void LANGUAGE plpgsql AS $$
DECLARE r record;
BEGIN
  IF s !~ '^[a-z_][a-z0-9_]{0,62}$' THEN RAISE EXCEPTION 'bad schema name %', s; END IF;
  EXECUTE format('CREATE SCHEMA IF NOT EXISTS %I', s);
  EXECUTE format('GRANT USAGE ON SCHEMA %I TO kernel_app', s);
  IF to_regclass(format('%I.org_closure', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.org_closure (LIKE public.org_closure INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.org_closure ADD PRIMARY KEY (tenant_id, ancestor, descendant)', s);
    PERFORM kernel_protect(format('%I.org_closure', s)::regclass);
  END IF;
  IF to_regclass(format('%I.trail', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.trail (LIKE public.trail INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.trail ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.trail', s)::regclass);
  END IF;
  EXECUTE format('CREATE INDEX IF NOT EXISTS trail_record ON %I.trail (tenant_id, record_id)', s);
  IF to_regclass(format('%I.config_values', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.config_values (LIKE public.config_values INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.config_values ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.config_values', s)::regclass);
  END IF;
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS config_values_key ON %I.config_values (tenant_id, key)', s);
  IF to_regclass(format('%I.config_versions', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.config_versions (LIKE public.config_versions INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.config_versions ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.config_versions', s)::regclass);
  END IF;
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS config_versions_tenant ON %I.config_versions (tenant_id)', s);
  IF to_regclass(format('%I.org_unit_config_values', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.org_unit_config_values (LIKE public.org_unit_config_values INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.org_unit_config_values ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.org_unit_config_values', s)::regclass);
  END IF;
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS org_unit_config_values_key ON %I.org_unit_config_values (tenant_id, key, org_unit_id)', s);
  IF to_regclass(format('%I.account_links', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.account_links (LIKE public.account_links INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.account_links ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.account_links', s)::regclass);
  END IF;
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS account_links_account ON %I.account_links (tenant_id, account_id)', s);
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS account_links_actor ON %I.account_links (tenant_id, actor_id)', s);
  IF to_regclass(format('%I.contact_points', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.contact_points (LIKE public.contact_points INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.contact_points ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.contact_points', s)::regclass);
  END IF;
  EXECUTE format('CREATE INDEX IF NOT EXISTS contact_points_party ON %I.contact_points (tenant_id, party_id, channel)', s);
  IF to_regclass(format('%I.deliveries', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.deliveries (LIKE public.deliveries INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.deliveries ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.deliveries', s)::regclass);
  END IF;
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS deliveries_once ON %I.deliveries (tenant_id, flow, step, recipient_id, channel, record_id, occurrence_key)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS deliveries_due ON %I.deliveries (tenant_id, state, next_at)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS deliveries_sent_to ON %I.deliveries (tenant_id, reached_id, channel, sent_at)', s);
  IF to_regclass(format('%I.saved_views', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.saved_views (LIKE public.saved_views INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.saved_views ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.saved_views', s)::regclass);
  END IF;
  EXECUTE format('CREATE INDEX IF NOT EXISTS saved_views_owner ON %I.saved_views (tenant_id, entity, owner_id)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS saved_views_role ON %I.saved_views (tenant_id, entity, role)', s);
  IF to_regclass(format('%I.jobs', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.jobs (LIKE public.jobs INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.jobs ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.jobs', s)::regclass);
  END IF;
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS jobs_once ON %I.jobs (tenant_id, job_key)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS jobs_due ON %I.jobs (tenant_id, state, next_at)', s);
  IF to_regclass(format('%I.command_replays', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.command_replays (LIKE public.command_replays INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.command_replays ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.command_replays', s)::regclass);
  END IF;
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS command_replays_once ON %I.command_replays (tenant_id, actor_id, replay_key)', s);
  IF to_regclass(format('%I.access_policies', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.access_policies (LIKE public.access_policies INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.access_policies ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.access_policies', s)::regclass);
  END IF;
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS access_policies_version ON %I.access_policies (tenant_id, version DESC)', s);
  IF to_regclass(format('%I.org_units', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.org_units (LIKE public.org_units INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.org_units ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.org_units', s)::regclass);
  END IF;
  EXECUTE format('CREATE INDEX IF NOT EXISTS org_units_tenant_name ON %I.org_units (tenant_id, name)', s);
  IF to_regclass(format('%I.memberships', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.memberships (LIKE public.memberships INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.memberships ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.memberships', s)::regclass);
  END IF;
  EXECUTE format('CREATE INDEX IF NOT EXISTS memberships_actor ON %I.memberships (tenant_id, actor_id)', s);
  IF to_regclass(format('%I.delegations', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.delegations (LIKE public.delegations INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.delegations ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.delegations', s)::regclass);
  END IF;
  EXECUTE format('CREATE INDEX IF NOT EXISTS delegations_pair ON %I.delegations (tenant_id, actor_id, subject_id)', s);
  IF to_regclass(format('%I.invitations', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.invitations (LIKE public.invitations INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.invitations ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.invitations', s)::regclass);
  END IF;
  EXECUTE format('CREATE INDEX IF NOT EXISTS invitations_actor ON %I.invitations (tenant_id, actor_id)', s);
  IF to_regclass(format('%I.periods', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.periods (LIKE public.periods INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.periods ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.periods', s)::regclass);
  END IF;
  EXECUTE format('CREATE INDEX IF NOT EXISTS periods_tenant_ends ON %I.periods (tenant_id, ends_on)', s);
  IF to_regclass(format('%I.series', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.series (LIKE public.series INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.series ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.series', s)::regclass);
  END IF;
  EXECUTE format('CREATE INDEX IF NOT EXISTS series_tenant_starts ON %I.series (tenant_id, starts_at DESC)', s);
  IF to_regclass(format('%I.occurrences', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.occurrences (LIKE public.occurrences INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.occurrences ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.occurrences', s)::regclass);
  END IF;
  EXECUTE format('CREATE INDEX IF NOT EXISTS occ_tenant_starts ON %I.occurrences (tenant_id, starts_at DESC)', s);
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS occ_series_key ON %I.occurrences (tenant_id, series_id, original_start)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS occ_parent ON %I.occurrences (tenant_id, parent_id)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS occ_classroom_starts ON %I.occurrences (tenant_id, classroom_id, starts_at)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS occ_provider_starts ON %I.occurrences (tenant_id, provider_id, starts_at)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS occ_beneficiary_starts ON %I.occurrences (tenant_id, beneficiary_id, starts_at)', s);
  IF to_regclass(format('%I.participations', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.participations (LIKE public.participations INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.participations ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.participations', s)::regclass);
  END IF;
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS part_occurrence_party ON %I.participations (tenant_id, occurrence_id, party_id)', s);
  IF to_regclass(format('%I.reports', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.reports (LIKE public.reports INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.reports ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.reports', s)::regclass);
  END IF;
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS reports_occurrence ON %I.reports (tenant_id, occurrence_id)', s);
  IF to_regclass(format('%I.learners', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.learners (LIKE public.learners INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.learners ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.learners', s)::regclass);
  END IF;
  EXECUTE format('CREATE INDEX IF NOT EXISTS learners_tenant_name ON %I.learners (tenant_id, last_name, first_name)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS learners_tenant_site ON %I.learners (tenant_id, site_id)', s);
  IF to_regclass(format('%I.individuals', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.individuals (LIKE public.individuals INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.individuals ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.individuals', s)::regclass);
  END IF;
  EXECUTE format('CREATE INDEX IF NOT EXISTS individuals_tenant_name ON %I.individuals (tenant_id, last_name, first_name)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS individuals_tenant_site ON %I.individuals (tenant_id, site_id)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS individuals_tenant_kind ON %I.individuals (tenant_id, kind, last_name)', s);
  IF to_regclass(format('%I.cohorts', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.cohorts (LIKE public.cohorts INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.cohorts ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.cohorts', s)::regclass);
  END IF;
  EXECUTE format('CREATE INDEX IF NOT EXISTS cohorts_tenant_name ON %I.cohorts (tenant_id, name)', s);
  IF to_regclass(format('%I.service_types', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.service_types (LIKE public.service_types INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.service_types ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.service_types', s)::regclass);
  END IF;
  EXECUTE format('CREATE INDEX IF NOT EXISTS service_types_tenant_name ON %I.service_types (tenant_id, name)', s);
  IF to_regclass(format('%I.classrooms', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.classrooms (LIKE public.classrooms INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.classrooms ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.classrooms', s)::regclass);
  END IF;
  EXECUTE format('CREATE INDEX IF NOT EXISTS classrooms_tenant_site ON %I.classrooms (tenant_id, site_id, name)', s);
  IF to_regclass(format('%I.engagements', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.engagements (LIKE public.engagements INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.engagements ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.engagements', s)::regclass);
  END IF;
  EXECUTE format('CREATE INDEX IF NOT EXISTS engagements_tenant_site ON %I.engagements (tenant_id, site_id)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS engagements_tenant_provider ON %I.engagements (tenant_id, provider_id)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS engagements_tenant_beneficiary ON %I.engagements (tenant_id, beneficiary_id)', s);
  IF to_regclass(format('%I.availabilities', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.availabilities (LIKE public.availabilities INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.availabilities ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.availabilities', s)::regclass);
  END IF;
  EXECUTE format('CREATE INDEX IF NOT EXISTS availabilities_party ON %I.availabilities (tenant_id, party_id, valid_from)', s);
  IF to_regclass(format('%I.capacities', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.capacities (LIKE public.capacities INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.capacities ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.capacities', s)::regclass);
  END IF;
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS capacities_party ON %I.capacities (tenant_id, party_id)', s);
  IF to_regclass(format('%I.proposals', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.proposals (LIKE public.proposals INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.proposals ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.proposals', s)::regclass);
  END IF;
  EXECUTE format('CREATE INDEX IF NOT EXISTS proposals_tenant_site ON %I.proposals (tenant_id, site_id)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS proposals_tenant_provider ON %I.proposals (tenant_id, provider_id)', s);
  IF to_regclass(format('%I.report_sections', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.report_sections (LIKE public.report_sections INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.report_sections ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.report_sections', s)::regclass);
  END IF;
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS report_sections_once ON %I.report_sections (tenant_id, report_id, author_id)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS report_sections_site_status ON %I.report_sections (tenant_id, site_id, status)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS report_sections_author ON %I.report_sections (tenant_id, author_id)', s);
  IF to_regclass(format('%I.report_scores', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.report_scores (LIKE public.report_scores INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.report_scores ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.report_scores', s)::regclass);
  END IF;
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS report_scores_once ON %I.report_scores (tenant_id, section_id, participation_id)', s);
  IF to_regclass(format('%I.session_feedback', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.session_feedback (LIKE public.session_feedback INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.session_feedback ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.session_feedback', s)::regclass);
  END IF;
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS session_feedback_once ON %I.session_feedback (tenant_id, occurrence_id, beneficiary_id)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS session_feedback_provider ON %I.session_feedback (tenant_id, provider_id, created_at)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS session_feedback_site ON %I.session_feedback (tenant_id, site_id, created_at)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS session_feedback_beneficiary ON %I.session_feedback (tenant_id, beneficiary_id, created_at)', s);
  -- CHECK constraints follow public (a later migration may have changed them).
  FOR r IN SELECT t.relname, c.conname, pg_get_constraintdef(c.oid) AS def
    FROM pg_constraint c JOIN pg_class t ON t.oid = c.conrelid JOIN pg_namespace n ON n.oid = t.relnamespace
    WHERE n.nspname = 'public' AND c.contype = 'c' AND t.relname = ANY (ARRAY['org_closure', 'trail', 'config_values', 'config_versions', 'org_unit_config_values', 'account_links', 'contact_points', 'deliveries', 'saved_views', 'jobs', 'command_replays', 'access_policies', 'org_units', 'memberships', 'delegations', 'invitations', 'periods', 'series', 'occurrences', 'participations', 'reports', 'learners', 'individuals', 'cohorts', 'service_types', 'classrooms', 'engagements', 'availabilities', 'capacities', 'proposals', 'report_sections', 'report_scores', 'session_feedback']) LOOP
    IF NOT EXISTS (SELECT 1 FROM pg_constraint c2 JOIN pg_class t2 ON t2.oid = c2.conrelid
      JOIN pg_namespace n2 ON n2.oid = t2.relnamespace WHERE n2.nspname = s AND t2.relname = r.relname
      AND c2.conname = r.conname AND pg_get_constraintdef(c2.oid) = r.def) THEN
      EXECUTE format('ALTER TABLE %I.%I DROP CONSTRAINT IF EXISTS %I', s, r.relname, r.conname);
      EXECUTE format('ALTER TABLE %I.%I ADD CONSTRAINT %I %s', s, r.relname, r.conname, r.def);
    END IF;
  END LOOP;
END $$;
