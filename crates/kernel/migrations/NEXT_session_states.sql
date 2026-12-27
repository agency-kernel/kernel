-- Where a session stands within its state, and what a roster shows of someone (k-session-states:
-- packs/tutoring/blueprints/occurrence.yaml, participation.yaml). Expand only: `phase` is empty until a session is
-- derived again; `stage` and `attendance_state` are generated, so adding them rewrites the tables once. Both tables are
-- partitioned in public, so this migration adds the columns to every placement itself.
ALTER TABLE occurrences
  ADD COLUMN IF NOT EXISTS phase text CHECK (phase IN ('to_launch', 'closed')),
  ADD COLUMN IF NOT EXISTS stage text GENERATED ALWAYS AS ((CASE WHEN ((status = 'in_progress') AND (phase = 'to_launch')) THEN 'to_launch' ELSE (CASE WHEN ((((phase = 'closed') AND (status <> 'planned')) AND (status <> 'in_progress')) AND ((status <> 'cancelled') AND (status <> 'archived'))) THEN 'closed' ELSE status END) END)) STORED;
DO $$ DECLARE s text; BEGIN
  FOR s IN SELECT DISTINCT schema_name FROM tenants
           WHERE schema_name IS NOT NULL AND to_regnamespace(schema_name) IS NOT NULL LOOP
    IF to_regclass(format('%I.occurrences', s)) IS NOT NULL THEN
      EXECUTE format($add$ALTER TABLE %I.occurrences
  ADD COLUMN IF NOT EXISTS phase text CHECK (phase IN ('to_launch', 'closed')),
  ADD COLUMN IF NOT EXISTS stage text GENERATED ALWAYS AS ((CASE WHEN ((status = 'in_progress') AND (phase = 'to_launch')) THEN 'to_launch' ELSE (CASE WHEN ((((phase = 'closed') AND (status <> 'planned')) AND (status <> 'in_progress')) AND ((status <> 'cancelled') AND (status <> 'archived'))) THEN 'closed' ELSE status END) END)) STORED$add$, s);
    END IF;
  END LOOP;
END $$;
ALTER TABLE participations
  ADD COLUMN IF NOT EXISTS attendance_state text GENERATED ALWAYS AS ((CASE WHEN (status <> 'active') THEN NULL ELSE (CASE WHEN (attendance IS NULL) THEN (CASE WHEN (joined_at IS NOT NULL) THEN 'present' ELSE 'expected' END) ELSE (CASE WHEN ((attendance = 'absent_excused') OR (attendance = 'absent_unexcused')) THEN 'absent' ELSE attendance END) END) END)) STORED;
DO $$ DECLARE s text; BEGIN
  FOR s IN SELECT DISTINCT schema_name FROM tenants
           WHERE schema_name IS NOT NULL AND to_regnamespace(schema_name) IS NOT NULL LOOP
    IF to_regclass(format('%I.participations', s)) IS NOT NULL THEN
      EXECUTE format($add$ALTER TABLE %I.participations
  ADD COLUMN IF NOT EXISTS attendance_state text GENERATED ALWAYS AS ((CASE WHEN (status <> 'active') THEN NULL ELSE (CASE WHEN (attendance IS NULL) THEN (CASE WHEN (joined_at IS NOT NULL) THEN 'present' ELSE 'expected' END) ELSE (CASE WHEN ((attendance = 'absent_excused') OR (attendance = 'absent_unexcused')) THEN 'absent' ELSE attendance END) END) END)) STORED$add$, s);
    END IF;
  END LOOP;
END $$;
