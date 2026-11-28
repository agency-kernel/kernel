# Contract v4

- **Status:** frozen (27 Nov 2026), from branch `feat/conflict-rules-every-writer` (planning step 5: every refusal
  at once, ADR 024 amendment 3), on top of [v3](contract-v3.md). The branch first froze this as v2, then v3; PR 39 and
  PR 42 merged their versions first, so this one is renumbered (contract-v1.md §5).
- **Frozen files:** `contracts/v4/surface.txt`, `contracts/v4/http.json`, `contracts/v4/http-modules.json`
  (unchanged copy of v3's), digests in `contracts/frozen.yaml`.
- **Everything else** is as in [contract v1](contract-v1.md) to [v3](contract-v3.md): what is frozen, how it is
  read, the checks, versioning and the open items.

## What changed

| Shape | v3 | v4 |
|---|---|---|
| `kernel_api::Reason` | `{ code, params }` | `{ code, params, also: Vec<Reason> }`: the other refusals of the same answer, flat, exact repeats dropped |
| `Reason::gather(all) -> Option<Reason>` | none | new: the first refusal carries the rest in `also` (`None` for no refusal) |
| `Reason::each(self) -> Vec<Reason>` | none | new: the first refusal and every one in `also`, in order |
| Problem document (any refusal) | `{ code, params, status, retryable? }` | the same keys, for the first refusal, plus `errors: [{ code, params, status }]`, every refusal of the answer (the first included), each with its declared status; one undeclared code still makes the whole answer `internal.error` |
| Batch refusals (`Records::batch`, its dry run) | the first refused write's first refusal | every refusal of every refused write; with more than one write, each carries `write` (its position, from 0) in `params` |

`http-modules.json` holds successful answers only and did not change.

## Who must follow

- **Code that builds a `Reason` with a struct literal** adds `also: Vec::new()`, or uses `Reason::new` (which
  already does). Modules on kernel-api that match on `Reason { code, params }` add `..`.
- **Code that reads a refusal** (modules handling a `PortError`, the renderer, clients of the HTTP edge) that wants
  every refusal reads `Reason::each` or the problem document's `errors`; reading `code` and `params` alone still
  gives the first, as in v3.
- **Clients that parse a batch refusal** read `params.write` to place each refusal on its write.
- **Packs:** nothing changes; reason codes and their statuses are as in v3.
