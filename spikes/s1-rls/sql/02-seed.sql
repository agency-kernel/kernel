-- Run with -v batch=0..3 in parallel. Ids are deterministic so the client can compute them.
INSERT INTO occurrences (tenant_id, id, starts_at, ends_at, status, title, updated_at)
SELECT t.id, md5(t.no || ':' || n)::uuid, ts, ts + interval '1 hour',
       (ARRAY['planned','done','cancelled'])[1 + n % 3], 'Occurrence ' || n, timestamptz '2024-01-01'
FROM tenants t
CROSS JOIN LATERAL generate_series(1, t.occ_count) n
CROSS JOIN LATERAL (SELECT timestamptz '2024-01-01' + (n::float8 / t.occ_count) * interval '1095 days' AS ts) x
WHERE t.no % 4 = :batch;

INSERT INTO participations (tenant_id, id, occurrence_id, party_id, role, attendance, updated_at)
SELECT t.id, md5('x' || t.no || ':' || n || ':' || k)::uuid, md5(t.no || ':' || n)::uuid,
       md5('p' || t.no || ':' || ((n * 7 + k * 13) % t.parties))::uuid,
       CASE k WHEN 1 THEN 'provider' ELSE 'beneficiary' END,
       (ARRAY['expected','present','absent','late'])[1 + (n + k) % 4], timestamptz '2024-01-01'
FROM tenants t
CROSS JOIN LATERAL generate_series(1, t.occ_count) n
CROSS JOIN LATERAL generate_series(1, 3) k
WHERE t.no % 4 = :batch;
