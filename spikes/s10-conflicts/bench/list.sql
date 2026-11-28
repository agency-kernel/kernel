@PICK@
@CTX@
SELECT tenant_id, id, starts_at, status, title FROM @T@ WHERE tenant_id = md5('t'||:tno)::uuid AND starts_at < timestamptz '2026-06-01' ORDER BY starts_at DESC LIMIT 50;
END;
