# Architecture summary

The illustrated version with diagrams and examples is [architecture.html](architecture.html). This file is the text summary.

## Thesis

Change the product by changing data, not by redeploying code. Design targets (not measured): a new form field on
web and mobile in under an hour with no app-store release; a permission change in minutes, tested before it goes live;
a new agency live in under a day from a template.

## Layers

1. **Clients:** web (React, TanStack, shadcn/ui), mobile (Expo), Studio (admin for agencies), partners (public API, webhooks).
   Web and mobile render server-sent UI schemas; they ship a renderer, not hard-coded screens.
2. **API gateway:** Rust, Axum. Resolves the tenant, checks the token, rate-limits.
3. **Kernel (identical for every agency):** tenancy, identity (Zitadel), policy (Cedar policy language), manifest engine
   (entities, fields, forms, workflows), capabilities (ports + adapters), event outbox.
4. **Business modules:** Rust crates, switched on per tenant (sessions, scheduling, messaging, billing, reporting).
5. **Plugins and provider adapters:** WASM (wasmtime, Component Model) at named hooks; adapters such as LiveKit behind ports.
6. **Data:** PostgreSQL only at first (row-level security, JSONB, full-text, pgvector); outbox → NATS JetStream;
   DuckDB on Parquet as the analytics copy; Restate for durable workflows and automation timers.

## Key mechanisms

- **Manifest / blueprints:** YAML declares entities, fields, forms, workflow states. The engine generates additive
  migrations, API fields, TypeScript types and UI schemas.
- **Two walls for access:** a Cedar decision on every request, then Postgres row-level security. Every allow and deny is audited.
- **One policy decision drives four outputs:** route checks, list filters (policy → SQL condition), field visibility
  (shown, masked, hidden), and navigation and buttons per user.
- **Dynamic roles:** code defines only the action vocabulary. Agencies define roles, labels, scopes (org tree,
  relationships, status, time, delegation), field rules. Safety: grant only what you hold, last-admin protection,
  second approver for sensitive actions, "view as", impact diff.
- **Integrations:** each capability (video, messaging, payments, files, calendar, signature/SSO) is a versioned port.
  Providers are adapters chosen per agency in config. Webhooks are normalized into platform events.
  Every adapter passes a shared conformance suite.
- **Automations (Flows):** every domain event and user action is a typed event. Rules: match trigger and conditions →
  wait / unless (durable timers) → resolve recipients relative to the record → delivery rules (consent, quiet hours,
  dedup, rate limits, digests, budgets) → render templates per channel and language → channel adapters (email, SMS,
  push, in-app, WhatsApp, webhook, task). Delivery results come back as events. Simulation on past events before publish.
- **Data playground (Insights):** per-tenant analytics copy; plain-language questions turned into SQL limited to the tenant.
- **Three levels of change:** config (minutes) → plugin (hours) → module (days). Start as config; write a plugin when
  config can't express it; write a module when three or more agencies need the same plugin.

## Guardrails (fitness functions)

Four stages: compile time, pull request gate, preview, runtime. Rules include: modules never reach into each other;
every table tenant-scoped with RLS; no route without a permission action; no cross-tenant access (analyzer + generated
tests); additive-only migrations; backward-compatible APIs and events; adapter conformance; UI uses only the generated
client, registered components and design tokens; three golden tenants run full E2E; performance budgets; plugin limits;
automations type-checked with loop limits and send budgets; role changes can't escalate; secrets only as vault references.
Long term: a written architecture constitution read by people and agents, versioned contracts, every bug class becomes
a rule, exceptions expire, the kernel stays small, one release train with per-tenant flags.

## Delivery plan (target ~10 weeks to a demo)

1. Weeks 1–2: kernel skeleton, RLS, login, policy check on every route, outbox, CI with preview environments,
   architecture checks. Spikes first: RLS at 1,000 tenants, Cedar list filtering, offline sync choice.
2. Weeks 3–5: manifest engine v1, generated API and types, server-driven forms on web.
3. Weeks 6–8: first module end to end with the first adapter (LiveKit), Studio with diff/preview/rollback, mobile shell.
4. Weeks 9–10: data playground, one WASM hook, a second demo agency configured only through Studio.
