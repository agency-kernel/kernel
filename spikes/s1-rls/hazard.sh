#!/usr/bin/env bash
# The pooling hazard: a session-level tenant setting left on a pooled server connection.
# Uses the 'hazard' pool (one server connection) so the second client surely reuses it.
set -uo pipefail
B=(docker exec -i ap-s1-pg psql -X -q -t -A "host=bouncer port=6432 dbname=hazard user=app password=app")
T1="md5('t1')::uuid::text"
echo "1) client A sets the tenant at SESSION level (the bug), then disconnects"
"${B[@]}" -c "SELECT set_config('app.tenant_id', $T1, false), set_config('app.tenant_at', extract(epoch FROM now())::text, false)" >/dev/null
echo "2) client B, no tenant context, reads through the same pool"
echo "   naive policy (trusts any app.tenant_id):      $("${B[@]}" -c 'SELECT count(*) FROM hazard_naive') rows of tenant 1 visible"
echo "   fail-closed policy (must be set in this txn): $("${B[@]}" -c "SELECT count(*) FROM occurrences WHERE starts_at < now()") rows visible"
"${B[@]}" -c "RESET app.tenant_id; RESET app.tenant_at" >/dev/null
