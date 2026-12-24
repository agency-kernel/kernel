# Lessons from bo-platform-tenants (ADR 029)

| Rule | Check | Status |
|---|---|---|
| Closing a tenant is decided by the live row inside every tenant transaction (`tenant_ctx`), never by a server's cache; caches only save background work the visit. | `a_suspended_tenant_is_closed_at_once_and_opens_again` runs a second server with a warm cache | test |
| A door past a wall has one caller module, checked by reading the sources. | `only_the_platform_module_opens_a_suspended_tenant` | test |
| Two branches that each raise the same count (`KERNEL_TABLES: [&str; N]`) merge cleanly and do not compile: after main moves, build the merged tree, not only `git merge-tree`. | none yet: found by hand on bo-operator-identity | rule |
