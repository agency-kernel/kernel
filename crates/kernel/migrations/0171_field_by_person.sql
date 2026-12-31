-- A field an agency adds may be the person's own to answer (ADR 038 point 5; the owner's yes of 30 Dec 2026). Off for
-- every field there is. Placements get the column from 9999.
ALTER TABLE tenant_fields ADD COLUMN IF NOT EXISTS by_person boolean NOT NULL DEFAULT false;
