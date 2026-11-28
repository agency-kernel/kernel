-- Kernel-side identity tables for spike S7. Applied by the token-exchange service at start (idempotent).
-- Platform tables (no tenant_id RLS): tenants, account_links, invitations. Every other table is tenant data
-- behind forced RLS, read only inside a TenantTx (SET LOCAL app.tenant_id), even by the identity code.

CREATE TABLE IF NOT EXISTS tenants (
  id            text PRIMARY KEY,
  name          text NOT NULL,
  agency_code   text UNIQUE,
  custom_domain text UNIQUE,
  idp_org_id    text,             -- set only for agencies that bring their own SSO (agency-owned organisation)
  idp_id        text,             -- the federated identity provider inside that organisation
  sso_required  boolean NOT NULL DEFAULT false,
  branding      jsonb NOT NULL
);

CREATE TABLE IF NOT EXISTS parties (
  id           uuid PRIMARY KEY,
  tenant_id    text NOT NULL REFERENCES tenants,
  kind         text NOT NULL CHECK (kind IN ('person', 'organisation')),
  display_name text NOT NULL,
  synthetic    boolean NOT NULL DEFAULT false
);

-- Account (identity provider user id) -> one Party per tenant (ADR 018). Platform table: the exchange must find
-- the tenants of an account before any tenant context exists.
CREATE TABLE IF NOT EXISTS account_links (
  account_id text NOT NULL,
  tenant_id  text NOT NULL REFERENCES tenants,
  party_id   uuid NOT NULL REFERENCES parties,
  idp_org_id text NOT NULL,        -- organisation the account must come from (platform or agency-owned)
  linked_at  timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (account_id, tenant_id)
);

CREATE TABLE IF NOT EXISTS memberships (
  id         uuid PRIMARY KEY,
  tenant_id  text NOT NULL REFERENCES tenants,
  party_id   uuid NOT NULL REFERENCES parties,
  org_unit   text NOT NULL,
  role       text NOT NULL,
  valid_from timestamptz NOT NULL DEFAULT now(),
  valid_to   timestamptz
);

CREATE TABLE IF NOT EXISTS relationships (
  id              uuid PRIMARY KEY,
  tenant_id       text NOT NULL REFERENCES tenants,
  from_party      uuid NOT NULL REFERENCES parties,
  to_party        uuid NOT NULL REFERENCES parties,
  type            text NOT NULL,
  legal_authority boolean NOT NULL DEFAULT false,
  valid_to        timestamptz
);

CREATE TABLE IF NOT EXISTS contact_points (
  id        uuid PRIMARY KEY,
  tenant_id text NOT NULL REFERENCES tenants,
  party_id  uuid NOT NULL REFERENCES parties,
  channel   text NOT NULL CHECK (channel IN ('email', 'sms', 'postal')),
  value     text NOT NULL,
  verified  boolean NOT NULL DEFAULT false,
  purposes  text[] NOT NULL DEFAULT '{}'
);

CREATE TABLE IF NOT EXISTS profile_pins (
  party_id        uuid PRIMARY KEY REFERENCES parties,
  tenant_id       text NOT NULL REFERENCES tenants,
  pin_hash        text NOT NULL,     -- scrypt, hex
  salt            text NOT NULL,
  failed_attempts int  NOT NULL DEFAULT 0,
  locked_at       timestamptz
);

CREATE TABLE IF NOT EXISTS records (
  id        text PRIMARY KEY,
  tenant_id text NOT NULL REFERENCES tenants,
  party_id  uuid REFERENCES parties,   -- subject of the record (a child's video room), if any
  title     text NOT NULL
);

CREATE TABLE IF NOT EXISTS invitations (
  token_hash text PRIMARY KEY,       -- sha256 of the link token; the token itself is never stored
  tenant_id  text NOT NULL REFERENCES tenants,
  party_id   uuid NOT NULL REFERENCES parties,
  expires_at timestamptz NOT NULL,
  used_at    timestamptz,
  used_by    text
);

DO $$
DECLARE t text;
BEGIN
  FOREACH t IN ARRAY ARRAY['parties','memberships','relationships','contact_points','profile_pins','records'] LOOP
    EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY', t);
    EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY', t);
    EXECUTE format('DROP POLICY IF EXISTS tenant_wall ON %I', t);
    EXECUTE format($p$CREATE POLICY tenant_wall ON %I
      USING (tenant_id = current_setting('app.tenant_id', true))
      WITH CHECK (tenant_id = current_setting('app.tenant_id', true))$p$, t);
  END LOOP;
END $$;

-- Principal scope, second wall behind the route checks (restrictive: AND-ed with the tenant wall).
-- A profile session sees only rows about its acting-for Party; a guest sees only its one record.
-- Columns are compared as text so the empty setting of other principals never hits a uuid cast.
DO $$
DECLARE r record;
BEGIN
  FOR r IN SELECT * FROM (VALUES
      ('parties', 'id::text'), ('memberships', 'party_id::text'), ('contact_points', 'party_id::text'),
      ('profile_pins', 'party_id::text'), ('records', 'party_id::text'),
      ('relationships', 'to_party::text')) AS v(t, col) LOOP
    EXECUTE format('DROP POLICY IF EXISTS profile_scope ON %I', r.t);
    EXECUTE format($p$CREATE POLICY profile_scope ON %I AS RESTRICTIVE
      USING (current_setting('app.principal_kind', true) IS DISTINCT FROM 'profile'
             OR %s = current_setting('app.acting_for', true))$p$, r.t, r.col);
    EXECUTE format('DROP POLICY IF EXISTS guest_scope ON %I', r.t);
    EXECUTE format($p$CREATE POLICY guest_scope ON %I AS RESTRICTIVE
      USING (current_setting('app.principal_kind', true) IS DISTINCT FROM 'guest' %s)$p$, r.t,
      CASE WHEN r.t = 'records' THEN $q$OR id = current_setting('app.record_id', true)$q$ ELSE '' END);
  END LOOP;
END $$;

GRANT SELECT ON tenants, account_links TO kernel_app;
GRANT SELECT, UPDATE ON invitations TO kernel_app;
GRANT INSERT ON account_links TO kernel_app;
GRANT SELECT ON parties, memberships, relationships, contact_points, records TO kernel_app;
GRANT SELECT, UPDATE ON profile_pins TO kernel_app;
