ALTER TABLE occurrences ADD PRIMARY KEY (tenant_id, id);
CREATE INDEX occ_tenant_starts ON occurrences (tenant_id, starts_at DESC);
ALTER TABLE participations ADD PRIMARY KEY (tenant_id, id);
CREATE INDEX part_tenant_occ ON participations (tenant_id, occurrence_id);
CREATE INDEX part_tenant_party ON participations (tenant_id, party_id, occurrence_id);
