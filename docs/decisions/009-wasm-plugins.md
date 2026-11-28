# 009. WASM plugins with declared scopes and limits

- **Status:** accepted, confirmed by spike S5 (26 Nov 2026; `spikes/s5-wasm/RESULTS.md`)
- **Date:** 2026-11-26

## Context

Agency-specific logic must not enter the core and must not be able to harm the platform.

## Decision

Plugins are WASM components (wasmtime, Component Model, WIT interfaces) called at named hooks. Each plugin has a manifest: hooks, data scopes, allowed hosts, memory, CPU fuel and timeout. Plugins are signed, reviewed and installed per tenant with consent; their data access goes through the same policies as a user.

**Rules confirmed by S5 (after an independent review):**
1. A fresh store per call (pooling allocator), with fuel **and** an epoch deadline; host functions check the call
   deadline on entry and pass the remaining time to ports (neither fuel nor epochs interrupt host code).
2. One linker per plugin holding only its declared world; an undeclared import refuses the plugin at load. No WASI
   unless allow-listed.
3. Every host call is scope-checked; a denial aborts the call. Data access goes through the query port with the
   host's tenant and a Cedar decision for the acting principal; invisible and missing records look the same.
4. Platform ceilings on every limit, plus a per-call host-memory budget; lengths are checked in guest memory before
   anything is copied. Refusal details from plugins are clipped and sanitised.
5. Events of a failed call are dropped (host outbox commits only on success).
6. A version is immutable: digest = SHA-256(canonical manifest + bytes); republishing id@version with other content
   is refused; ids belong to one publisher. A tenant consents to a digest, so wider scopes need a new install.
   Kill switches per tenant survive upgrades; a global kill per digest; unload refused while pinned.
7. Cost: about 12 µs per call (instance + call), 31 µs for a handler with a Cedar read; scoring 10,000 candidates in
   one batched call 0.66 ms. Hooks that take collections must be batched.

## Alternatives considered

- Embedded scripting (Lua/JS) with host access: weak isolation.
- Webhooks only: no synchronous hooks.

## Consequences

- Interface versions must be maintained.

## How it is enforced or revisited

Plugin certification suite; runtime limits and a kill switch per tenant.
