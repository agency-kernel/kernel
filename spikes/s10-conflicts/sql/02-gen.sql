-- Scope (table `scope`, see run.sh): 100 small + 20 medium + 2 large tenants, to fit the runner time cap.
-- Conflict-free seed on the S1 tenant shape. Run with -v batch=0..3 in parallel (tenant no % 4).
-- Per tenant: r rooms (4 / 16 / 120 by size class), 2r providers. Occurrence n sits in room n % r, slot (n-1)/r,
-- one hour long, slots spaced >= 175 minutes apart over 1,095 days, so nothing overlaps. Every 4th occurrence has
-- no room (remote), every 10th is cancelled. The provider of occurrence n is party n % 2r (distinct inside a slot).
INSERT INTO occ_c (tenant_id, id, starts_at, ends_at, status, title, room_id, site_id)
SELECT t.id, md5(t.no || ':' || n)::uuid, s, s + interval '1 hour',
       CASE WHEN n % 10 = 9 THEN 'cancelled' ELSE 'planned' END, 'Occurrence ' || n,
       CASE WHEN n % 4 = 0 THEN NULL ELSE md5('r' || t.no || ':' || (n % r))::uuid END, n % 5
FROM tenants t
CROSS JOIN LATERAL (SELECT CASE t.size_class WHEN 'small' THEN 4 WHEN 'medium' THEN 16 ELSE 120 END AS r) rr
CROSS JOIN LATERAL generate_series(1, t.occ_count) n
CROSS JOIN LATERAL (SELECT timestamptz '2024-01-01'
   + ((n - 1) / r) * ((1095 * 1440 / ceil(t.occ_count::numeric / r))::int) * interval '1 minute' AS s) x
WHERE t.no % 4 = :batch AND t.no IN (SELECT no FROM scope);

INSERT INTO prov_c (tenant_id, occurrence_id, party_id, starts_at, ends_at, status)
SELECT o.tenant_id, o.id, md5('p' || t.no || ':' || (n % (2 * r)))::uuid, o.starts_at, o.ends_at, o.status
FROM tenants t
CROSS JOIN LATERAL (SELECT CASE t.size_class WHEN 'small' THEN 4 WHEN 'medium' THEN 16 ELSE 120 END AS r) rr
CROSS JOIN LATERAL generate_series(1, t.occ_count) n
JOIN occ_c o ON o.tenant_id = t.id AND o.id = md5(t.no || ':' || n)::uuid
WHERE t.no % 4 = :batch AND t.no IN (SELECT no FROM scope);
