-- Small seed: 3 tenants x 3 sites, 60 occurrences per tenant, 2 participations each, 10 parties.
-- Users (ids are global; roles are per tenant):
--   coord_a  coordinator of sites 1 and 2 in its tenant
--   coord_b  coordinator of site 3
--   tutor_1, tutor_2  deliver occurrences (provider_id)
--   multi    coordinator of site 1 in tenant 1 AND tenant 2 (one token per tenant)
TRUNCATE tenants, sites, occurrences, participations, parties, user_roles, sync_scopes, api_idempotency, api_write_log CASCADE;

CREATE OR REPLACE FUNCTION s3_id(label text) RETURNS uuid LANGUAGE sql IMMUTABLE AS $$ SELECT md5(label)::uuid $$;

INSERT INTO tenants (id, no, name) SELECT s3_id('t' || n), n, 'Tenant ' || n FROM generate_series(1, 3) n;
INSERT INTO sites (tenant_id, id, name)
SELECT s3_id('t' || t), s3_id('t' || t || '-site' || s), 'Site ' || s FROM generate_series(1, 3) t, generate_series(1, 3) s;

INSERT INTO occurrences (tenant_id, id, site_id, provider_id, starts_at, ends_at, status, title, notes, data)
SELECT s3_id('t' || t), s3_id('t' || t || '-occ' || o),
       s3_id('t' || t || '-site' || (1 + o % 3)),
       s3_id('t' || t || '-tutor_' || (1 + o % 2)),
       timestamptz '2026-12-01 08:00+00' + (o || ' hours')::interval,
       timestamptz '2026-12-01 09:00+00' + (o || ' hours')::interval,
       CASE WHEN o % 10 = 0 THEN 'archived' ELSE 'planned' END,
       'T' || t || ' occurrence ' || o, NULL, jsonb_build_object('internal', 'server only ' || o)
FROM generate_series(1, 3) t, generate_series(1, 60) o;

INSERT INTO participations (tenant_id, id, occurrence_id, site_id, party_id, role)
SELECT o.tenant_id, s3_id(o.id::text || '-provider'), o.id, o.site_id, o.provider_id, 'provider' FROM occurrences o
UNION ALL
SELECT o.tenant_id, s3_id(o.id::text || '-beneficiary'), o.id, o.site_id,
       s3_id(t.no::text || '-party' || (1 + abs(hashtext(o.id::text)) % 10)), 'beneficiary'
FROM occurrences o JOIN tenants t ON t.id = o.tenant_id;

INSERT INTO parties (tenant_id, id, site_id, name, phone, email)
SELECT s3_id('t' || t), s3_id(t || '-party' || p), s3_id('t' || t || '-site' || (1 + p % 3)), 'Party ' || p,
       '+33 1 00 00 00 ' || lpad(p::text, 2, '0'), 'party' || p || '@example.test'
FROM generate_series(1, 3) t, generate_series(1, 10) p
UNION ALL  -- tutors are parties too (their own contact record)
SELECT s3_id('t' || t), s3_id('t' || t || '-tutor_' || k), s3_id('t' || t || '-site1'), 'Tutor ' || k, NULL, NULL
FROM generate_series(1, 3) t, generate_series(1, 2) k;

INSERT INTO user_roles (tenant_id, user_id, role, scope_site)
SELECT s3_id('t' || t), s3_id('t' || t || '-coord_a'), 'coordinator', s3_id('t' || t || '-site' || s)
FROM generate_series(1, 3) t, generate_series(1, 2) s
UNION ALL SELECT s3_id('t' || t), s3_id('t' || t || '-coord_b'), 'coordinator', s3_id('t' || t || '-site3') FROM generate_series(1, 3) t
UNION ALL SELECT s3_id('t' || t), s3_id('t' || t || '-tutor_' || k), 'tutor', '00000000-0000-0000-0000-000000000000'::uuid FROM generate_series(1, 3) t, generate_series(1, 2) k
UNION ALL SELECT s3_id('t' || t), s3_id('multi'), 'coordinator', s3_id('t' || t || '-site1') FROM generate_series(1, 2) t;
