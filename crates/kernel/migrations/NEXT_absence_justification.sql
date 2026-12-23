-- Absence justification of a remote tutorial (f-absence-justify): who was absent and why, when it was answered, whether
-- a new answer is allowed, and the flag lists filter on. Set only by the session's commands. Expand only: no backfill;
-- the flag is generated, so adding it rewrites the table once. Occurrences are partitioned in public, so this
-- migration adds the columns to every placement itself.
ALTER TABLE occurrences ADD COLUMN IF NOT EXISTS absent_party text CHECK (absent_party IN ('beneficiary', 'provider', 'both'));
ALTER TABLE occurrences ADD COLUMN IF NOT EXISTS absence_reason text CHECK (absence_reason IN ('illness', 'family', 'technical', 'forgot', 'other'));
ALTER TABLE occurrences ADD COLUMN IF NOT EXISTS justified_at timestamptz;
ALTER TABLE occurrences ADD COLUMN IF NOT EXISTS rejustify_allowed boolean NOT NULL DEFAULT false;
ALTER TABLE occurrences ADD COLUMN IF NOT EXISTS justification text GENERATED ALWAYS AS ((CASE WHEN ((kind <> 'tutorial') OR (delivery_mode <> 'remote')) THEN NULL ELSE (CASE WHEN rejustify_allowed THEN 'to_justify' ELSE (CASE WHEN (justified_at IS NOT NULL) THEN 'justified' ELSE (CASE WHEN (((status = 'beneficiary_absent') OR (status = 'provider_absent')) OR (status = 'missed')) THEN 'to_justify' ELSE NULL END) END) END) END)) STORED;
DO $$ DECLARE s text; BEGIN
  FOR s IN SELECT DISTINCT schema_name FROM tenants
           WHERE schema_name IS NOT NULL AND to_regnamespace(schema_name) IS NOT NULL LOOP
    IF to_regclass(format('%I.occurrences', s)) IS NOT NULL THEN
      EXECUTE format('ALTER TABLE %I.occurrences
        ADD COLUMN IF NOT EXISTS absent_party text CHECK (absent_party IN (''beneficiary'', ''provider'', ''both'')),
        ADD COLUMN IF NOT EXISTS absence_reason text CHECK (absence_reason IN (''illness'', ''family'', ''technical'', ''forgot'', ''other'')),
        ADD COLUMN IF NOT EXISTS justified_at timestamptz,
        ADD COLUMN IF NOT EXISTS rejustify_allowed boolean NOT NULL DEFAULT false,
        ADD COLUMN IF NOT EXISTS justification text GENERATED ALWAYS AS ((CASE WHEN ((kind <> ''tutorial'') OR (delivery_mode <> ''remote'')) THEN NULL ELSE (CASE WHEN rejustify_allowed THEN ''to_justify'' ELSE (CASE WHEN (justified_at IS NOT NULL) THEN ''justified'' ELSE (CASE WHEN (((status = ''beneficiary_absent'') OR (status = ''provider_absent'')) OR (status = ''missed'')) THEN ''to_justify'' ELSE NULL END) END) END) END)) STORED', s);
    END IF;
  END LOOP;
END $$;
