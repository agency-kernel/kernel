-- Back-office details of an occurrence (packs/tutoring/blueprints/occurrence.yaml, KD3: D12) and the pair and delivery
-- mode of a series (series.yaml, G60). Expand only: nullable columns, or a default; each rule is the CHECK the
-- generator writes for it, the budget total is the generated column it writes, and the theme, event type and activity
-- labels are the stored copies of their references' display. Series is a plain table, so 9999
-- gives own-schema placements its columns; occurrences are partitioned in public, so this migration adds theirs to
-- every placement itself (the CHECKs then come from kernel_create_tenant_schema in 9999).
ALTER TABLE series ADD COLUMN IF NOT EXISTS engagement_id uuid;
ALTER TABLE series ADD COLUMN IF NOT EXISTS delivery_mode text NOT NULL DEFAULT 'in_person' CHECK (delivery_mode IN ('in_person', 'remote'));
ALTER TABLE occurrences ADD COLUMN IF NOT EXISTS meeting_type text CHECK (meeting_type IN ('information', 'welcome', 'collective'));
ALTER TABLE occurrences ADD COLUMN IF NOT EXISTS audience text CHECK (audience IN ('tutors', 'guardians'));
ALTER TABLE occurrences ADD COLUMN IF NOT EXISTS max_participants int8 CHECK (max_participants BETWEEN 1 AND 100);
ALTER TABLE occurrences ADD COLUMN IF NOT EXISTS theme_id uuid;
ALTER TABLE occurrences ADD COLUMN IF NOT EXISTS event_type_id uuid;
ALTER TABLE occurrences ADD COLUMN IF NOT EXISTS activity_id uuid;
ALTER TABLE occurrences ADD COLUMN IF NOT EXISTS budget_other int8 CHECK (budget_other BETWEEN 0 AND 100000000);
ALTER TABLE occurrences ADD COLUMN IF NOT EXISTS staff_fte int8 CHECK (staff_fte BETWEEN 0 AND 100000);
ALTER TABLE occurrences ADD COLUMN IF NOT EXISTS staff_unit_cost int8 CHECK (staff_unit_cost BETWEEN 0 AND 10000000);
ALTER TABLE occurrences ADD COLUMN IF NOT EXISTS theme_label text;
ALTER TABLE occurrences ADD COLUMN IF NOT EXISTS event_type_label text;
ALTER TABLE occurrences ADD COLUMN IF NOT EXISTS activity_label text;
ALTER TABLE occurrences ADD COLUMN IF NOT EXISTS budget_total int8 GENERATED ALWAYS AS ((CASE WHEN (((budget_other IS NULL) AND (staff_fte IS NULL)) AND (staff_unit_cost IS NULL)) THEN NULL ELSE ((CASE WHEN (budget_other IS NULL) THEN 0 ELSE budget_other END) + (CASE WHEN ((staff_fte IS NULL) OR (staff_unit_cost IS NULL)) THEN 0 ELSE ((staff_fte * staff_unit_cost) / 100) END)) END)) STORED;
DO $$ DECLARE s text; BEGIN
  FOR s IN SELECT DISTINCT schema_name FROM tenants
           WHERE schema_name IS NOT NULL AND to_regnamespace(schema_name) IS NOT NULL LOOP
    IF to_regclass(format('%I.occurrences', s)) IS NOT NULL THEN
      EXECUTE format('ALTER TABLE %I.occurrences
        ADD COLUMN IF NOT EXISTS meeting_type text,
        ADD COLUMN IF NOT EXISTS audience text,
        ADD COLUMN IF NOT EXISTS max_participants int8,
        ADD COLUMN IF NOT EXISTS theme_id uuid,
        ADD COLUMN IF NOT EXISTS event_type_id uuid,
        ADD COLUMN IF NOT EXISTS activity_id uuid,
        ADD COLUMN IF NOT EXISTS budget_other int8,
        ADD COLUMN IF NOT EXISTS staff_fte int8,
        ADD COLUMN IF NOT EXISTS staff_unit_cost int8,
        ADD COLUMN IF NOT EXISTS theme_label text,
        ADD COLUMN IF NOT EXISTS event_type_label text,
        ADD COLUMN IF NOT EXISTS activity_label text,
        ADD COLUMN IF NOT EXISTS budget_total int8 GENERATED ALWAYS AS ((CASE WHEN (((budget_other IS NULL) AND (staff_fte IS NULL)) AND (staff_unit_cost IS NULL)) THEN NULL ELSE ((CASE WHEN (budget_other IS NULL) THEN 0 ELSE budget_other END) + (CASE WHEN ((staff_fte IS NULL) OR (staff_unit_cost IS NULL)) THEN 0 ELSE ((staff_fte * staff_unit_cost) / 100) END)) END)) STORED', s);
    END IF;
  END LOOP;
END $$;
