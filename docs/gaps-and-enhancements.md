# Gaps and enhancements

Review of Frappe, Odoo, NocoBase, Twenty, Directus, Novu, n8n, Activepieces, Windmill, Temporal, OpenFGA, SpiceDB,
Cedar, Cerbos, Permify, Supabase, Shopify/Saleor/Medusa, Backstage, Zitadel, Lago, OpenMeter, Unleash, Flagsmith,
Electric, PowerSync, Extism, MCP (November 2026).

**Provenance:** about 11 doc pages were actually read (Medusa modules, Lago ingestion, Electric shapes, Extism host
functions, Unleash strategies, Backstage services, Temporal workflow definition, Cedar docs and docs.rs). Everything else
comes from the reviewers' prior knowledge. Confirm each point against current docs before it becomes a decision record.

## Decide before writing code

| Gap | Why it matters | Enhancement | Learned from |
|---|---|---|---|
| Agency config as copies | Every core upgrade needs a manual merge per agency | Config as overlays (patches on core) resolved at load time; upgrades report conflicts | Frappe property setters, Odoo inheritance |
| Renames lose data | Name-keyed fields turn a rename into delete + add | Immutable ids + changeable labels/API names, aliases, config format version + ordered migrators | Odoo external ids, Twenty metadata |
| One database size for all | Big tenants slow others; some demand own DB or region | Placement (shared / own schema / own DB) and region are tenant properties; build and test the move early | Supabase, Twenty |
| RLS at scale | Pooler can leak tenant setting; complex policies skip indexes | Set tenant per transaction, plain `tenant_id` comparisons, `tenant_id` first in indexes, partition, benchmark at 1,000 tenants | Supabase practice |
| List filtering from policies | Cedar partial evaluation is behind a feature flag, experimental (read on docs.rs) | Spike on real policies; fallback query planner for a policy subset (Cerbos style); RLS always applies | Cerbos |
| Where relationships live | Graph questions ("my team's students"); Cedar has no relationship store | Postgres relationship + closure tables first; SpiceDB/OpenFGA only if needed | Zanzibar |
| Offline mobile | Server-driven app useless without sync | Choose PowerSync or Electric early; sync rules from manifest; writes through checked API; conflict rule per entity | PowerSync, Electric |
| Editing a running automation | Changes the meaning of waiting runs | Immutable published versions, runs pinned to version, in-flight count in Studio, engine versions drain | Temporal, Restate |
| Duplicate / out-of-order messages | At-least-once delivery, out-of-order events | Idempotency key per step+recipient+channel, "sent, result unknown" state, per-record ordering, re-read record when firing | Novu, provider practice |

## Needed for the first real agency

- **Business basics:** child tables / line items, computed fields (safe expression language), gapless numbering, attachments, record history.
- **Documents:** versioned HTML templates → server-side PDF (largest missing piece).
- **Import / export / bulk edit:** column mapping, dry-run report, same permission path.
- **Search and translations:** Postgres FTS first, Meilisearch later with query-time permission filters; every config label is a translation key.
- **Preference centre and consent:** per channel and topic, critical bypass, one-click unsubscribe, consent history, WhatsApp opt-in and templates.
- **Timers:** fixed durations vs wall-clock-in-zone, DST rules, quiet hours defer; "from now on" vs capped backfill.
- **Approvals and failures:** approval step, dead-letter view, replay, error-handler automations, permanent vs transient failures.
- **Agency-owned provider accounts:** vault, health check, rotation, platform fallback, sender domain per agency.
- **Deletion, export, support access:** deletion workflow across all stores with proof and per-tenant keys; export and restore drills; time-boxed support access granted by the agency.
- **Revocation that sticks:** policy/relationship version tokens, event-driven cache invalidation, sensitive checks in-transaction.
- **Explainable refusals:** decision logs with policy and version, "explain why", policy test suites, roles generated only from structured inputs.
- **Files:** per-tenant prefixes, signed links, limits, virus scan before visible.

## Needed to scale and sell

Billing (usage events → Lago, entitlements), feature flags with sticky rollout and canary upgrades, plugin manifest +
signing + review + consent, public API (scoped keys, dated versions, sandbox, signed webhooks), MCP server running as
the user, realtime via NATS → websockets, per-tenant observability and cost, DR targets per tier, white-label (domains,
emails, theme, per-agency app builds as paid tier), accessibility built into components.

## Architecture changes

- **New kernel services:** overlay resolver, sequences, files, record history, preferences, entitlements and flags, metering.
- **New ports:** documents (PDF), search, offline sync.
- **Reuse, don't build:** Lago, Unleash, PowerSync or Electric, Meilisearch, possibly Novu's delivery layer.
