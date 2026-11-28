@PICK@
\set n random(1,:cnt)
@CTX@
SELECT tenant_id, id, status, title, data FROM @T@ WHERE tenant_id = md5('t'||:tno)::uuid AND id = md5(:tno||':'||:n)::uuid;
END;
