-- Copy the generated rows of batch :batch into variants a and b (same rows in every variant).
INSERT INTO occ_a SELECT * FROM occ_c WHERE tenant_id IN (SELECT id FROM tenants WHERE no % 4 = :batch);
INSERT INTO occ_b SELECT * FROM occ_c WHERE tenant_id IN (SELECT id FROM tenants WHERE no % 4 = :batch);
INSERT INTO prov_a SELECT * FROM prov_c WHERE tenant_id IN (SELECT id FROM tenants WHERE no % 4 = :batch);
INSERT INTO prov_b SELECT * FROM prov_c WHERE tenant_id IN (SELECT id FROM tenants WHERE no % 4 = :batch);
