#!/bin/sh
# Runs once on first start of the Postgres container: the kernel database and its RLS-bound application role.
# Also the empty zitadel database (start-from-init with a DSN expects it to exist).
set -eu
psql -v ON_ERROR_STOP=1 -U postgres -v pw="$KERNEL_APP_PASSWORD" <<'SQL'
CREATE ROLE kernel_app LOGIN PASSWORD :'pw' NOSUPERUSER NOBYPASSRLS;
CREATE DATABASE kernel;
CREATE DATABASE zitadel;  -- Zitadel creates its schema inside it (start-from-init)
SQL
