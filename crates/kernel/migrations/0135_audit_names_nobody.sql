-- The audit log names no person of an agency (ADR 048): the email of a first administrator goes from the rows that
-- hold it; the kernel writes it there no more. Per tenant (RLS is forced, also for the owner); the log is in public
-- for every placement, and an own database runs this itself. A second run changes nothing.
DO $$
DECLARE t uuid;
BEGIN
  FOR t IN SELECT id FROM public.tenants LOOP
    PERFORM set_config('app.tenant_id', t::text, true);
    PERFORM set_config('app.tenant_at', extract(epoch FROM now())::text, true);
    UPDATE public.audit_log SET to_value = to_value - 'admin_email'
     WHERE tenant_id = t AND action = 'tenant.create' AND to_value ? 'admin_email';
  END LOOP;
  PERFORM set_config('app.tenant_id', '', true);
  PERFORM set_config('app.tenant_at', '', true);
END $$;
