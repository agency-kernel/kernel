-- The platform operator suspends and reopens a tenant (crates/kernel/src/platform/tenants.rs, TENANTS_SQL).
-- Suspended tenants (ADR 029 item 2): no sign-in, read, write or send; all data is kept. The live row decides, inside
-- every tenant transaction, whatever a server has cached. It answers like an unknown tenant. The app role may set this one column and no other of `tenants`.
ALTER TABLE tenants ADD COLUMN IF NOT EXISTS suspended_at timestamptz;
GRANT UPDATE (suspended_at) ON tenants TO kernel_app;

-- The tenant context (0001) with one more question: is a suspended tenant let through? Only the platform operator's
-- own reads and the reopening ask for that.
CREATE OR REPLACE FUNCTION tenant_ctx_for(t uuid, write boolean, suspended_too boolean) RETURNS text
LANGUAGE plpgsql VOLATILE SECURITY INVOKER AS $$
DECLARE p record;
BEGIN
  PERFORM pg_catalog.set_config('app.tenant_id', t::text, true),
          pg_catalog.set_config('app.tenant_at', extract(epoch FROM pg_catalog.now())::text, true);
  IF write AND NOT pg_catalog.pg_try_advisory_xact_lock_shared(pg_catalog.hashtextextended(t::text, 0)) THEN
    RAISE EXCEPTION 'tenant % is being moved, retry', t USING ERRCODE = 'AP503';
  END IF;
  SELECT placement, schema_name, suspended_at INTO p FROM public.tenants WHERE id = t;
  IF NOT FOUND OR (p.suspended_at IS NOT NULL AND suspended_too IS NOT TRUE) THEN
    RAISE EXCEPTION 'unknown tenant' USING ERRCODE = 'AP404';
  END IF;
  IF write AND p.placement = 'moving' THEN
    RAISE EXCEPTION 'tenant % is being moved, retry', t USING ERRCODE = 'AP503';
  END IF;
  PERFORM pg_catalog.set_config('search_path', coalesce(pg_catalog.quote_ident(p.schema_name), 'public'), true);
  RETURN p.placement;
END $$;
REVOKE ALL ON FUNCTION tenant_ctx_for(uuid, boolean, boolean) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION tenant_ctx_for(uuid, boolean, boolean) TO kernel_app;

CREATE OR REPLACE FUNCTION tenant_ctx(t uuid, write boolean) RETURNS text
LANGUAGE plpgsql VOLATILE SECURITY INVOKER AS $$
BEGIN
  RETURN public.tenant_ctx_for(t, write, false);
END $$;
