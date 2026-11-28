-- S1c: tenant context set by the database, in the same round trip as the request.
--
-- tenant_ctx(tenant, write) is the first statement of every kernel transaction. It
--   1. sets the tenant and the fail-closed stamp transaction-locally (as before);
--   2. for writes, takes a SHARED per-tenant advisory lock without waiting. A placement move holds the same
--      lock EXCLUSIVE, so writes during a move are refused at once (SQLSTATE AP503, "busy, retry") instead of
--      landing in the old place. No sleep is needed for in-flight writes: the move waits for their locks;
--   3. reads the tenant's placement in a fresh snapshot (plpgsql statements in a VOLATILE function each take
--      one) AFTER the lock, and sets search_path from it. A stale app cache can no longer send a request to
--      the wrong schema; the app cache only chooses the database pool.
CREATE OR REPLACE FUNCTION tenant_ctx(t uuid, write boolean) RETURNS text
LANGUAGE plpgsql VOLATILE SECURITY INVOKER AS $$
DECLARE p record;
BEGIN
  PERFORM set_config('app.tenant_id', t::text, true),
          set_config('app.tenant_at', extract(epoch FROM now())::text, true);
  IF write AND NOT pg_try_advisory_xact_lock_shared(hashtextextended(t::text, 0)) THEN
    RAISE EXCEPTION 'tenant % is being moved, retry', t USING ERRCODE = 'AP503';
  END IF;
  SELECT placement, schema_name INTO p FROM public.tenants WHERE id = t;
  IF NOT FOUND THEN
    RAISE EXCEPTION 'unknown tenant' USING ERRCODE = 'AP404';
  END IF;
  PERFORM set_config('search_path', coalesce(quote_ident(p.schema_name) || ', public', 'public'), true);
  RETURN p.placement;
END $$;
REVOKE ALL ON FUNCTION tenant_ctx(uuid, boolean) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION tenant_ctx(uuid, boolean) TO app;

-- Bound every app transaction (PG 17), so the move's copy margin (10 s) provably covers every writer that
-- started before the bulk copy.
ALTER ROLE app SET transaction_timeout = '5s';
