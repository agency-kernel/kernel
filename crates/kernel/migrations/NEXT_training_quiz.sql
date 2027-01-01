-- A quiz among the media items (packs/tutoring/blueprints/media_item.yaml, quiz_question.yaml). Expand only, no
-- backfill: a third kind and two nullable shares. One new tenant table for its questions, as the generator writes it,
-- protected like every tenant table. Own-schema placements: 9999 adds the columns and the checks as they are in public;
-- kernel_create_tenant_schema, replaced with the body the generator now writes, creates the table there.
ALTER TABLE media_items ADD COLUMN IF NOT EXISTS pass_percent int8 CHECK (pass_percent BETWEEN 1 AND 100);
ALTER TABLE media_items ADD COLUMN IF NOT EXISTS trophy_percent int8 CHECK (trophy_percent BETWEEN 1 AND 100);
ALTER TABLE media_items DROP CONSTRAINT IF EXISTS media_items_kind_check;
ALTER TABLE media_items ADD CONSTRAINT media_items_kind_check CHECK (kind IN ('background', 'video', 'quiz'));

CREATE TABLE IF NOT EXISTS quiz_questions (
  tenant_id uuid NOT NULL,
  id uuid NOT NULL,
  quiz_id uuid NOT NULL,
  question text NOT NULL,
  answer_1 text NOT NULL,
  answer_2 text NOT NULL,
  answer_3 text,
  answer_4 text,
  answer_5 text,
  answer_6 text,
  right_answer int8 NOT NULL CHECK (right_answer BETWEEN 1 AND 6),
  explanation text,
  sort_order int8 NOT NULL DEFAULT 0 CHECK (sort_order BETWEEN 0 AND 100000),
  status text NOT NULL,
  version int8 NOT NULL DEFAULT 1,
  updated_at timestamptz NOT NULL DEFAULT now(),
  CONSTRAINT quiz_questions_status_values CHECK (status IN ('active', 'archived')),
  PRIMARY KEY (tenant_id, id)
);
CREATE INDEX IF NOT EXISTS quiz_questions_order ON quiz_questions (tenant_id, quiz_id, sort_order);
SELECT kernel_protect('quiz_questions');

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
  EXECUTE format('CREATE INDEX IF NOT EXISTS trail_entity_at ON %I.trail (tenant_id, entity, at)', s);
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
  IF to_regclass(format('%I.ui_overlays', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.ui_overlays (LIKE public.ui_overlays INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.ui_overlays ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.ui_overlays', s)::regclass);
  END IF;
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS ui_overlays_tenant ON %I.ui_overlays (tenant_id)', s);
  IF to_regclass(format('%I.config_drafts', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.config_drafts (LIKE public.config_drafts INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.config_drafts ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.config_drafts', s)::regclass);
  END IF;
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS config_drafts_tenant ON %I.config_drafts (tenant_id)', s);
  IF to_regclass(format('%I.config_snapshots', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.config_snapshots (LIKE public.config_snapshots INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.config_snapshots ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.config_snapshots', s)::regclass);
  END IF;
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS config_snapshots_version ON %I.config_snapshots (tenant_id, version)', s);
  IF to_regclass(format('%I.files', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.files (LIKE public.files INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.files ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.files', s)::regclass);
  END IF;
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS files_record_field ON %I.files (tenant_id, entity, record_id, field)', s);
  IF to_regclass(format('%I.popups', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.popups (LIKE public.popups INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.popups ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.popups', s)::regclass);
  END IF;
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS popups_tenant ON %I.popups (tenant_id)', s);
  IF to_regclass(format('%I.popup_marks', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.popup_marks (LIKE public.popup_marks INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.popup_marks ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.popup_marks', s)::regclass);
  END IF;
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS popup_marks_once ON %I.popup_marks (tenant_id, actor_id, popup, revision)', s);
  IF to_regclass(format('%I.org_unit_config_values', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.org_unit_config_values (LIKE public.org_unit_config_values INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.org_unit_config_values ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.org_unit_config_values', s)::regclass);
  END IF;
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS org_unit_config_values_key ON %I.org_unit_config_values (tenant_id, key, org_unit_id)', s);
  IF to_regclass(format('%I.config_groups', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.config_groups (LIKE public.config_groups INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.config_groups ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.config_groups', s)::regclass);
  END IF;
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS config_groups_name ON %I.config_groups (tenant_id, name)', s);
  IF to_regclass(format('%I.config_group_values', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.config_group_values (LIKE public.config_group_values INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.config_group_values ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.config_group_values', s)::regclass);
  END IF;
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS config_group_values_key ON %I.config_group_values (tenant_id, group_name, key)', s);
  IF to_regclass(format('%I.account_links', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.account_links (LIKE public.account_links INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.account_links ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.account_links', s)::regclass);
  END IF;
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS account_links_account ON %I.account_links (tenant_id, account_id)', s);
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS account_links_actor ON %I.account_links (tenant_id, actor_id)', s);
  IF to_regclass(format('%I.signup_codes', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.signup_codes (LIKE public.signup_codes INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.signup_codes ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.signup_codes', s)::regclass);
  END IF;
  EXECUTE format('CREATE INDEX IF NOT EXISTS signup_codes_address ON %I.signup_codes (tenant_id, channel, address)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS signup_codes_left_on ON %I.signup_codes (tenant_id, channel, left_at)', s);
  IF to_regclass(format('%I.client_diagnostics', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.client_diagnostics (LIKE public.client_diagnostics INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.client_diagnostics ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.client_diagnostics', s)::regclass);
  END IF;
  EXECUTE format('CREATE INDEX IF NOT EXISTS client_diagnostics_hour ON %I.client_diagnostics (tenant_id, hour)', s);
  IF to_regclass(format('%I.sign_ins', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.sign_ins (LIKE public.sign_ins INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.sign_ins ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.sign_ins', s)::regclass);
  END IF;
  EXECUTE format('CREATE INDEX IF NOT EXISTS sign_ins_actor ON %I.sign_ins (tenant_id, actor_id, at)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS sign_ins_at ON %I.sign_ins (tenant_id, at)', s);
  IF to_regclass(format('%I.family_codes', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.family_codes (LIKE public.family_codes INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.family_codes ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.family_codes', s)::regclass);
  END IF;
  EXECUTE format('CREATE INDEX IF NOT EXISTS family_codes_hash ON %I.family_codes (tenant_id, code_hash)', s);
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS family_codes_open ON %I.family_codes (tenant_id, actor_id) WHERE used_at IS NULL', s);
  IF to_regclass(format('%I.family_code_tries', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.family_code_tries (LIKE public.family_code_tries INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.family_code_tries ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.family_code_tries', s)::regclass);
  END IF;
  EXECUTE format('CREATE INDEX IF NOT EXISTS family_code_tries_caller ON %I.family_code_tries (tenant_id, actor_id, tried_at)', s);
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
  EXECUTE format('CREATE INDEX IF NOT EXISTS deliveries_record ON %I.deliveries (tenant_id, record_id)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS deliveries_sent_to ON %I.deliveries (tenant_id, reached_id, channel, sent_at)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS deliveries_log ON %I.deliveries (tenant_id, channel, created_at, id)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS deliveries_sent_on ON %I.deliveries (tenant_id, channel, sent_at)', s);
  IF to_regclass(format('%I.saved_views', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.saved_views (LIKE public.saved_views INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.saved_views ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.saved_views', s)::regclass);
  END IF;
  EXECUTE format('CREATE INDEX IF NOT EXISTS saved_views_owner ON %I.saved_views (tenant_id, entity, owner_id)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS saved_views_role ON %I.saved_views (tenant_id, entity, role)', s);
  IF to_regclass(format('%I.user_prefs', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.user_prefs (LIKE public.user_prefs INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.user_prefs ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.user_prefs', s)::regclass);
  END IF;
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS user_prefs_owner ON %I.user_prefs (tenant_id, owner_id)', s);
  IF to_regclass(format('%I.tenant_field_values', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.tenant_field_values (LIKE public.tenant_field_values INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.tenant_field_values ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.tenant_field_values', s)::regclass);
  END IF;
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS tenant_field_values_record ON %I.tenant_field_values (tenant_id, table_name, record_id)', s);
  IF to_regclass(format('%I.jobs', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.jobs (LIKE public.jobs INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.jobs ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.jobs', s)::regclass);
  END IF;
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS jobs_once ON %I.jobs (tenant_id, job_key)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS jobs_due ON %I.jobs (tenant_id, state, next_at)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS jobs_record ON %I.jobs (tenant_id, record_id)', s);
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
  IF to_regclass(format('%I.tenant_secrets', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.tenant_secrets (LIKE public.tenant_secrets INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.tenant_secrets ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.tenant_secrets', s)::regclass);
  END IF;
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS tenant_secrets_name ON %I.tenant_secrets (tenant_id, name)', s);
  IF to_regclass(format('%I.inbound_messages', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.inbound_messages (LIKE public.inbound_messages INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.inbound_messages ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.inbound_messages', s)::regclass);
  END IF;
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS inbound_messages_once ON %I.inbound_messages (tenant_id, source, message_id)', s);
  IF to_regclass(format('%I.tenant_connections', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.tenant_connections (LIKE public.tenant_connections INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.tenant_connections ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.tenant_connections', s)::regclass);
  END IF;
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS tenant_connections_kind ON %I.tenant_connections (tenant_id, kind)', s);
  IF to_regclass(format('%I.ai_calls', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.ai_calls (LIKE public.ai_calls INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.ai_calls ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.ai_calls', s)::regclass);
  END IF;
  EXECUTE format('CREATE INDEX IF NOT EXISTS ai_calls_month ON %I.ai_calls (tenant_id, made_at)', s);
  IF to_regclass(format('%I.crm_people', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.crm_people (LIKE public.crm_people INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.crm_people ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.crm_people', s)::regclass);
  END IF;
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS crm_people_once ON %I.crm_people (tenant_id, person_id)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS crm_people_due ON %I.crm_people (tenant_id, state, next_at)', s);
  IF to_regclass(format('%I.crm_runs', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.crm_runs (LIKE public.crm_runs INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.crm_runs ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.crm_runs', s)::regclass);
  END IF;
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS crm_runs_once ON %I.crm_runs (tenant_id, day)', s);
  IF to_regclass(format('%I.erasures', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.erasures (LIKE public.erasures INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.erasures ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.erasures', s)::regclass);
  END IF;
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS erasures_open ON %I.erasures (tenant_id, person_id) WHERE ended_at IS NULL', s);
  IF to_regclass(format('%I.automation_days', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.automation_days (LIKE public.automation_days INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.automation_days ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.automation_days', s)::regclass);
  END IF;
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS automation_days_once ON %I.automation_days (tenant_id, flow, day)', s);
  IF to_regclass(format('%I.training_people', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.training_people (LIKE public.training_people INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.training_people ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.training_people', s)::regclass);
  END IF;
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS training_people_once ON %I.training_people (tenant_id, person_id)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS training_people_due ON %I.training_people (tenant_id, state, next_at)', s);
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
  IF to_regclass(format('%I.signups', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.signups (LIKE public.signups INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.signups ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.signups', s)::regclass);
  END IF;
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS signups_one_open ON %I.signups (tenant_id, issuer, subject) WHERE status = ''requested''', s);
  IF to_regclass(format('%I.periods', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.periods (LIKE public.periods INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.periods ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.periods', s)::regclass);
  END IF;
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS periods_code ON %I.periods (tenant_id, code)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS periods_school_year ON %I.periods (tenant_id, school_year_id)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS periods_tenant_ends ON %I.periods (tenant_id, ends_on)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS periods_unit_kind ON %I.periods (tenant_id, org_unit_id, kind)', s);
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS periods_one_current ON %I.periods (tenant_id, org_unit_id) WHERE is_current = true AND kind = ''school_year''', s);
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
  EXECUTE format('CREATE INDEX IF NOT EXISTS occ_engagement_starts ON %I.occurrences (tenant_id, engagement_id, starts_at)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS occ_site ON %I.occurrences (tenant_id, site_id)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS occ_classroom_starts ON %I.occurrences (tenant_id, classroom_id, starts_at)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS occ_provider_starts ON %I.occurrences (tenant_id, provider_id, starts_at)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS occ_beneficiary_starts ON %I.occurrences (tenant_id, beneficiary_id, starts_at)', s);
  IF to_regclass(format('%I.occurrence_rooms', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.occurrence_rooms (LIKE public.occurrence_rooms INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.occurrence_rooms ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.occurrence_rooms', s)::regclass);
  END IF;
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS occurrence_rooms_occurrence ON %I.occurrence_rooms (tenant_id, occurrence_id)', s);
  IF to_regclass(format('%I.occurrence_boards', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.occurrence_boards (LIKE public.occurrence_boards INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.occurrence_boards ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.occurrence_boards', s)::regclass);
  END IF;
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS occurrence_boards_occurrence ON %I.occurrence_boards (tenant_id, occurrence_id)', s);
  IF to_regclass(format('%I.occurrence_watches', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.occurrence_watches (LIKE public.occurrence_watches INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.occurrence_watches ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.occurrence_watches', s)::regclass);
  END IF;
  EXECUTE format('CREATE INDEX IF NOT EXISTS occurrence_watches_occurrence ON %I.occurrence_watches (tenant_id, occurrence_id, watched_at)', s);
  IF to_regclass(format('%I.occurrence_guest_links', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.occurrence_guest_links (LIKE public.occurrence_guest_links INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.occurrence_guest_links ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.occurrence_guest_links', s)::regclass);
  END IF;
  EXECUTE format('CREATE INDEX IF NOT EXISTS occurrence_guest_links_occurrence ON %I.occurrence_guest_links (tenant_id, occurrence_id, created_at)', s);
  IF to_regclass(format('%I.occurrence_guest_joins', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.occurrence_guest_joins (LIKE public.occurrence_guest_joins INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.occurrence_guest_joins ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.occurrence_guest_joins', s)::regclass);
  END IF;
  EXECUTE format('CREATE INDEX IF NOT EXISTS occurrence_guest_joins_link ON %I.occurrence_guest_joins (tenant_id, link_id, joined_at)', s);
  IF to_regclass(format('%I.call_ratings', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.call_ratings (LIKE public.call_ratings INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.call_ratings ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.call_ratings', s)::regclass);
  END IF;
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS call_ratings_once ON %I.call_ratings (tenant_id, occurrence_id, rater_id)', s);
  IF to_regclass(format('%I.call_messages', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.call_messages (LIKE public.call_messages INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.call_messages ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.call_messages', s)::regclass);
  END IF;
  EXECUTE format('CREATE INDEX IF NOT EXISTS call_messages_by_session ON %I.call_messages (tenant_id, occurrence_id, sent_at)', s);
  IF to_regclass(format('%I.call_chat_reads', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.call_chat_reads (LIKE public.call_chat_reads INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.call_chat_reads ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.call_chat_reads', s)::regclass);
  END IF;
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS call_chat_reads_once_an_hour ON %I.call_chat_reads (tenant_id, occurrence_id, reader_id, hour)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS call_chat_reads_by_session ON %I.call_chat_reads (tenant_id, occurrence_id, hour)', s);
  IF to_regclass(format('%I.participations', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.participations (LIKE public.participations INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.participations ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.participations', s)::regclass);
  END IF;
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS part_occurrence_party ON %I.participations (tenant_id, occurrence_id, party_id)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS part_party ON %I.participations (tenant_id, party_id)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS part_booked_by ON %I.participations (tenant_id, booked_by)', s);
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
  EXECUTE format('CREATE INDEX IF NOT EXISTS learners_person ON %I.learners (tenant_id, person_id)', s);
  IF to_regclass(format('%I.individuals', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.individuals (LIKE public.individuals INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.individuals ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.individuals', s)::regclass);
  END IF;
  EXECUTE format('CREATE INDEX IF NOT EXISTS individuals_tenant_name ON %I.individuals (tenant_id, last_name, first_name)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS individuals_tenant_site ON %I.individuals (tenant_id, site_id)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS individuals_tenant_kind ON %I.individuals (tenant_id, kind, last_name)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS individuals_actor ON %I.individuals (tenant_id, actor_id)', s);
  IF to_regclass(format('%I.special_needs', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.special_needs (LIKE public.special_needs INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.special_needs ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.special_needs', s)::regclass);
  END IF;
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS special_needs_person ON %I.special_needs (tenant_id, person_id)', s);
  IF to_regclass(format('%I.background_checks', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.background_checks (LIKE public.background_checks INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.background_checks ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.background_checks', s)::regclass);
  END IF;
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS background_checks_person ON %I.background_checks (tenant_id, person_id)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS background_checks_site_status ON %I.background_checks (tenant_id, site_id, status)', s);
  IF to_regclass(format('%I.cohorts', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.cohorts (LIKE public.cohorts INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.cohorts ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.cohorts', s)::regclass);
  END IF;
  EXECUTE format('CREATE INDEX IF NOT EXISTS cohorts_tenant_name ON %I.cohorts (tenant_id, name)', s);
  IF to_regclass(format('%I.school_classes', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.school_classes (LIKE public.school_classes INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.school_classes ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.school_classes', s)::regclass);
  END IF;
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS school_classes_once ON %I.school_classes (tenant_id, site_id, school_year_id, name_key)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS school_classes_year ON %I.school_classes (tenant_id, school_year_id)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS school_classes_level ON %I.school_classes (tenant_id, level_id)', s);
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
  EXECUTE format('CREATE INDEX IF NOT EXISTS availabilities_programme ON %I.availabilities (tenant_id, programme_id, valid_from)', s);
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
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS report_scores_person ON %I.report_scores (tenant_id, section_id, beneficiary_id)', s);
  IF to_regclass(format('%I.session_feedback', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.session_feedback (LIKE public.session_feedback INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.session_feedback ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.session_feedback', s)::regclass);
  END IF;
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS session_feedback_once ON %I.session_feedback (tenant_id, occurrence_id, beneficiary_id)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS session_feedback_provider ON %I.session_feedback (tenant_id, provider_id, created_at)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS session_feedback_site ON %I.session_feedback (tenant_id, site_id, created_at)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS session_feedback_beneficiary ON %I.session_feedback (tenant_id, beneficiary_id, created_at)', s);
  IF to_regclass(format('%I.ref_items', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.ref_items (LIKE public.ref_items INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.ref_items ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.ref_items', s)::regclass);
  END IF;
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS ref_items_kind_code ON %I.ref_items (tenant_id, kind, code)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS ref_items_kind_order ON %I.ref_items (tenant_id, kind, sort_order)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS ref_items_parent ON %I.ref_items (tenant_id, parent_id)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS ref_items_link ON %I.ref_items (tenant_id, link_id)', s);
  IF to_regclass(format('%I.option_lists', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.option_lists (LIKE public.option_lists INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.option_lists ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.option_lists', s)::regclass);
  END IF;
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS option_lists_code ON %I.option_lists (tenant_id, code)', s);
  IF to_regclass(format('%I.option_values', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.option_values (LIKE public.option_values INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.option_values ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.option_values', s)::regclass);
  END IF;
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS option_values_code ON %I.option_values (tenant_id, list_id, code)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS option_values_order ON %I.option_values (tenant_id, list_id, sort_order)', s);
  IF to_regclass(format('%I.tenant_fields', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.tenant_fields (LIKE public.tenant_fields INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.tenant_fields ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.tenant_fields', s)::regclass);
  END IF;
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS tenant_fields_code ON %I.tenant_fields (tenant_id, entity, code)', s);
  IF to_regclass(format('%I.programmes', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.programmes (LIKE public.programmes INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.programmes ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.programmes', s)::regclass);
  END IF;
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS programmes_code ON %I.programmes (tenant_id, code)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS programmes_order ON %I.programmes (tenant_id, sort_order, label)', s);
  IF to_regclass(format('%I.vsc_reports', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.vsc_reports (LIKE public.vsc_reports INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.vsc_reports ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.vsc_reports', s)::regclass);
  END IF;
  EXECUTE format('CREATE INDEX IF NOT EXISTS vsc_reports_person ON %I.vsc_reports (tenant_id, person_id, period_starts_on)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS vsc_reports_site_status ON %I.vsc_reports (tenant_id, site_id, status)', s);
  IF to_regclass(format('%I.assessments', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.assessments (LIKE public.assessments INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.assessments ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.assessments', s)::regclass);
  END IF;
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS assessments_once_a_year ON %I.assessments (tenant_id, site_id, person_id, assessment_type, school_year, moment)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS assessments_person ON %I.assessments (tenant_id, person_id, assessment_type)', s);
  IF to_regclass(format('%I.volunteer_assessments', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.volunteer_assessments (LIKE public.volunteer_assessments INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.volunteer_assessments ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.volunteer_assessments', s)::regclass);
  END IF;
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS volunteer_assessments_once ON %I.volunteer_assessments (tenant_id, site_id, person_id, kind, school_year)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS volunteer_assessments_person ON %I.volunteer_assessments (tenant_id, person_id, kind)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS volunteer_assessments_site_status ON %I.volunteer_assessments (tenant_id, site_id, status)', s);
  IF to_regclass(format('%I.daily_reports', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.daily_reports (LIKE public.daily_reports INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.daily_reports ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.daily_reports', s)::regclass);
  END IF;
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS daily_reports_once ON %I.daily_reports (tenant_id, site_id, day)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS daily_reports_day ON %I.daily_reports (tenant_id, day)', s);
  IF to_regclass(format('%I.media_items', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.media_items (LIKE public.media_items INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.media_items ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.media_items', s)::regclass);
  END IF;
  EXECUTE format('CREATE INDEX IF NOT EXISTS media_items_kind_order ON %I.media_items (tenant_id, kind, sort_order)', s);
  IF to_regclass(format('%I.quiz_questions', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.quiz_questions (LIKE public.quiz_questions INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.quiz_questions ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.quiz_questions', s)::regclass);
  END IF;
  EXECUTE format('CREATE INDEX IF NOT EXISTS quiz_questions_order ON %I.quiz_questions (tenant_id, quiz_id, sort_order)', s);
  IF to_regclass(format('%I.site_profiles', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.site_profiles (LIKE public.site_profiles INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.site_profiles ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.site_profiles', s)::regclass);
  END IF;
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS site_profiles_unit ON %I.site_profiles (tenant_id, org_unit_id)', s);
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS site_profiles_code ON %I.site_profiles (tenant_id, code)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS site_profiles_city ON %I.site_profiles (tenant_id, city)', s);
  IF to_regclass(format('%I.site_contacts', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.site_contacts (LIKE public.site_contacts INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.site_contacts ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.site_contacts', s)::regclass);
  END IF;
  EXECUTE format('CREATE INDEX IF NOT EXISTS site_contacts_unit ON %I.site_contacts (tenant_id, org_unit_id, sort_order)', s);
  IF to_regclass(format('%I.partners', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.partners (LIKE public.partners INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.partners ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.partners', s)::regclass);
  END IF;
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS partners_code ON %I.partners (tenant_id, code)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS partners_kind_name ON %I.partners (tenant_id, kind, name)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS partners_sport ON %I.partners (tenant_id, sport_id)', s);
  IF to_regclass(format('%I.legacy_refs', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.legacy_refs (LIKE public.legacy_refs INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.legacy_refs ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.legacy_refs', s)::regclass);
  END IF;
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS legacy_refs_old_id ON %I.legacy_refs (tenant_id, kind, old_id)', s);
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS legacy_refs_person ON %I.legacy_refs (tenant_id, person_id)', s);
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS legacy_refs_pair ON %I.legacy_refs (tenant_id, pair_id)', s);
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS legacy_refs_school ON %I.legacy_refs (tenant_id, school_id)', s);
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS legacy_refs_session ON %I.legacy_refs (tenant_id, session_id)', s);
  IF to_regclass(format('%I.event_summaries', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.event_summaries (LIKE public.event_summaries INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.event_summaries ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.event_summaries', s)::regclass);
  END IF;
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS event_summaries_once ON %I.event_summaries (tenant_id, occurrence_id)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS event_summaries_site ON %I.event_summaries (tenant_id, site_id, created_at)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS event_summaries_provider ON %I.event_summaries (tenant_id, provider_id, created_at)', s);
  IF to_regclass(format('%I.event_guests', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.event_guests (LIKE public.event_guests INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.event_guests ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.event_guests', s)::regclass);
  END IF;
  EXECUTE format('CREATE INDEX IF NOT EXISTS event_guests_event ON %I.event_guests (tenant_id, occurrence_id, created_at)', s);
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS event_guests_place ON %I.event_guests (tenant_id, occurrence_id, place_no)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS event_guests_due ON %I.event_guests (tenant_id, status, ends_at)', s);
  IF to_regclass(format('%I.notification_settings', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.notification_settings (LIKE public.notification_settings INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.notification_settings ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.notification_settings', s)::regclass);
  END IF;
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS notification_settings_actor ON %I.notification_settings (tenant_id, actor_id)', s);
  IF to_regclass(format('%I.commitment_signatures', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.commitment_signatures (LIKE public.commitment_signatures INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.commitment_signatures ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.commitment_signatures', s)::regclass);
  END IF;
  EXECUTE format('CREATE INDEX IF NOT EXISTS commitment_signatures_person ON %I.commitment_signatures (tenant_id, individual_id, signed_on)', s);
  IF to_regclass(format('%I.session_ratings', s)) IS NULL THEN
    EXECUTE format('CREATE TABLE %I.session_ratings (LIKE public.session_ratings INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING GENERATED)', s);
    EXECUTE format('ALTER TABLE %I.session_ratings ADD PRIMARY KEY (tenant_id, id)', s);
    PERFORM kernel_protect(format('%I.session_ratings', s)::regclass);
  END IF;
  EXECUTE format('CREATE UNIQUE INDEX IF NOT EXISTS session_ratings_once ON %I.session_ratings (tenant_id, report_id, participation_id)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS session_ratings_party ON %I.session_ratings (tenant_id, party_id, created_at)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS session_ratings_site ON %I.session_ratings (tenant_id, site_id, created_at)', s);
  EXECUTE format('CREATE INDEX IF NOT EXISTS session_ratings_occurrence ON %I.session_ratings (tenant_id, occurrence_id)', s);
  -- CHECK constraints follow public (a later migration may have changed them).
  FOR r IN SELECT t.relname, c.conname, pg_get_constraintdef(c.oid) AS def
    FROM pg_constraint c JOIN pg_class t ON t.oid = c.conrelid JOIN pg_namespace n ON n.oid = t.relnamespace
    WHERE n.nspname = 'public' AND c.contype = 'c' AND t.relname = ANY (ARRAY['org_closure', 'trail', 'config_values', 'config_versions', 'ui_overlays', 'config_drafts', 'config_snapshots', 'files', 'popups', 'popup_marks', 'org_unit_config_values', 'config_groups', 'config_group_values', 'account_links', 'signup_codes', 'client_diagnostics', 'sign_ins', 'family_codes', 'family_code_tries', 'contact_points', 'deliveries', 'saved_views', 'user_prefs', 'tenant_field_values', 'jobs', 'command_replays', 'access_policies', 'tenant_secrets', 'inbound_messages', 'tenant_connections', 'ai_calls', 'crm_people', 'crm_runs', 'erasures', 'automation_days', 'training_people', 'org_units', 'memberships', 'delegations', 'invitations', 'signups', 'periods', 'series', 'occurrences', 'occurrence_rooms', 'occurrence_boards', 'occurrence_watches', 'occurrence_guest_links', 'occurrence_guest_joins', 'call_ratings', 'call_messages', 'call_chat_reads', 'participations', 'reports', 'learners', 'individuals', 'special_needs', 'background_checks', 'cohorts', 'school_classes', 'service_types', 'classrooms', 'engagements', 'availabilities', 'capacities', 'proposals', 'report_sections', 'report_scores', 'session_feedback', 'ref_items', 'option_lists', 'option_values', 'tenant_fields', 'programmes', 'vsc_reports', 'assessments', 'volunteer_assessments', 'daily_reports', 'media_items', 'quiz_questions', 'site_profiles', 'site_contacts', 'partners', 'legacy_refs', 'event_summaries', 'event_guests', 'notification_settings', 'commitment_signatures', 'session_ratings']) LOOP
    IF NOT EXISTS (SELECT 1 FROM pg_constraint c2 JOIN pg_class t2 ON t2.oid = c2.conrelid
      JOIN pg_namespace n2 ON n2.oid = t2.relnamespace WHERE n2.nspname = s AND t2.relname = r.relname
      AND c2.conname = r.conname AND pg_get_constraintdef(c2.oid) = r.def) THEN
      EXECUTE format('ALTER TABLE %I.%I DROP CONSTRAINT IF EXISTS %I', s, r.relname, r.conname);
      EXECUTE format('ALTER TABLE %I.%I ADD CONSTRAINT %I %s', s, r.relname, r.conname, r.def);
    END IF;
  END LOOP;
END $$;
