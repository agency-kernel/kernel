# 026. Rate and body limits at the edge, per actor and per tenant

- **Status:** accepted
- **Date:** 2026-11-27

## Context

Live form validation previews every draft as the real write's unit of work, rolled back (C11, C129):
each preview takes the write's row locks. The renderer debounces, but nothing stopped a client that does not, and
nothing bounded writes, commands or request bodies at all. Guard GA14 records what went wrong elsewhere: limits
bypassed by an IP list or a static header, an IP ban that hit a whole office, tests budgeting their 4xx.

## Decision

1. **One layer for every route.** The outermost layer of the router (`crates/server/src/edge.rs`) runs before any
   route, module gate or fallback. No route declares a limit and no route is exempt.
2. **Classes, not routes.** A request is a *read* (`GET`, `HEAD`, `OPTIONS`), a *preview* or a *write* (every
   other request: records, commands, views). A preview is a write on a route declared `preview: true` in the route
   registry (`crates/server/routes.yaml`: the routes whose handler honours `?dry_run=true`) whose query that
   handler will read as `?dry_run=true` (the same parse). So a request counted as a preview cannot run as a write:
   `?dry_run=true` on any other route is a write. Reads keep their own, higher limit.
3. **Keyed after authentication.** Token buckets per (tenant, actor, class) and per (tenant, class), keyed by the
   verified token only: never an acting-for header, a request parameter or an address, and there is no bypass list.
   A request is admitted only when both buckets hold a token; a refused request takes none.
4. **Declared limits.** `edge.<class>_per_minute`, `edge.<class>_burst`, `edge.tenant_<class>_per_minute` and
   `edge.body_max_bytes` are registry keys (ADR 024) with min and max, platform and tenant scope, and `ceiling`: a
   tenant lowers the platform value, never raises it. `edge.limits_refresh_seconds` (platform) is how long the
   edge keeps a tenant's resolved values before reading them again.
5. **Declared refusals.** `edge.rate_limited` (429, params `class`, `scope` (`actor` or `tenant`), `retry_after`)
   with a `Retry-After` header carrying the same seconds; `edge.body_too_large` (413, `max`). A declared
   `Content-Length` over the limit is refused before the body is read; a body is never read past the limit.
6. **Before authentication.** A request without a valid token is not counted (its handler refuses it, 401, before
   any database work) and its body is held to the platform value. *Amendment, 26 Dec:* the app's files are asked
   without a token and now hold the agency's own colours (`crates/server/src/look.rs`). No such request asks the database
   itself: a task of the server reads an agency's colours, one read at a time per agency and app, at most once per
   `ui.look_cache_seconds`, whoever asks or leaves. Only agencies the build names are read.

7. **Guests (amendment, row k-call-guests part 2).** One route takes a caller without an account: a guest's join to
   a session's call with a guest link (`POST /v1/guest-join`, section `guest` of the route registry). It has no
   token and no actor, so its handler counts it, in the edge's sixth class, *guest*, before any database work: one
   token each from the link's bucket (per tenant and link), the client address's bucket (where the deployment reads
   one: the trusted proxy's header, hashed with a key drawn per process, kept nowhere) and the tenant's
   (`edge.guest_per_minute` and `edge.guest_burst` for the link and the address, `edge.tenant_guest_per_minute`;
   `scope` `link`, `address` or `tenant`). Every refusal of a join (an unknown link, tenant or secret, a body that is
   no link) is one not-found answer and counts for the address: one that had `edge.guest_refused_per_minute_address`
   (platform) refused in a minute is refused at once, before the body is read. A wrong secret costs the same as the
   right one, so guessing is held by the link's bucket as well as the address's.

## Alternatives considered

- Per-route limits in `routes.yaml`: every new route would need one, and the preview of a route would be another
  route. Classes cover every route with three pairs of keys.
- A fixed window counter: allows twice the limit across a window edge; a bucket's burst is explicit.
- A shared store (Postgres or a cache) now: one instance runs today; see below.

## Consequences

- Limits are per server process. With several instances behind a balancer an actor can get up to the limit per
  instance; a shared bucket store replaces the in-process map when a second instance is deployed.
- Address-keyed limits for unauthenticated traffic (GA14: "by IP only before") need a trusted client-address source
  (the proxy's header), which this deployment does not declare yet.
  The guest class uses that source where the deployment declares it; without it, a guest's join is still counted
  per link and per tenant.
- Edge buckets use the process's monotonic clock, not the tenant clock of the test API: tests set small limits.

## How it is enforced or revisited

HTTP tests `crates/server/tests/edge.rs` and unit tests in `edge.rs`; mutation entries `edge-*` in
`tests/mutations.d/`; the registry fitness tests (ADR 024) for the keys and codes; the H11 scan (no literal
limit in `crates/server/src`).
