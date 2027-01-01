-- The audit log keeps that somebody asked to see what a person sees, not the words they typed for it (ADR 048; the
-- owner's yes of 30 Dec 2026). The kernel writes them there no more; the rows it wrote take the word of an erase.
-- That text alone changes and no row goes. Per tenant, as 0135: RLS is forced, also for the owner of the table.
-- A second run changes nothing.
DO $$
DECLARE t uuid;
BEGIN
  FOR t IN SELECT id FROM public.tenants LOOP
    PERFORM set_config('app.tenant_id', t::text, true);
    PERFORM set_config('app.tenant_at', extract(epoch FROM now())::text, true);
    UPDATE public.audit_log SET reason = 'forgotten'
     WHERE tenant_id = t AND action = 'assisted.ask' AND NOT reason_generated AND reason <> 'forgotten';
  END LOOP;
  PERFORM set_config('app.tenant_id', '', true);
  PERFORM set_config('app.tenant_at', '', true);
END $$;
