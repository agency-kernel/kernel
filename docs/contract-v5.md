# Contract v5

- **Status:** frozen (28 Nov 2026), from branch `feat/matching` (planning step 12, ADR 022: the matching module), on
  top of [v4](contract-v4.md). The branch's additive changes were renumbered onto main's newest version
  (contract-v1.md §5).
- **Frozen files:** `contracts/v5/surface.txt`; `contracts/v5/http.json` and `contracts/v5/http-modules.json` are
  unchanged copies of v4's (successful answers of the generic and module routes did not change). Digests in
  `contracts/frozen.yaml`.
- **Everything else** is as in [contract v1](contract-v1.md) to [v4](contract-v4.md): what is frozen, how it is
  read, the checks, versioning and the open items.

## What changed

All changes are additive.

| Shape | v4 | v5 |
|---|---|---|
| `kernel_api::CAPABILITIES` | `records` 1.0.0 | `records` 1.1.0 |
| `kernel_api::ListFilter` | none | new: `All`, `Any`, `Eq`, `In`, `NotIn`, `Range`, `IsEmpty`, `IsNotEmpty` (the back-office filter vocabulary, typed) |
| `ListQuery` | `filters, order_by, limit, offset, search` | the same, plus `filter: Option<ListFilter>`, checked against the list contract and compiled inside the caller's view; `ListQuery::typed(f)` sets it |
| `manifest::CommandDecl`, `manifest::UpdateDecl` | no `module_only` | `module_only: bool` (default `false`): the generic edges refuse it, only a module writes it |
| `manifest::Manifest` | no `matching` | `matching: MatchingFile` (pack's `matching.yaml`, format `matching/1`); `manifest::matching` module |
| Routes | none for matching | `POST /v1/matching/proposals`, `POST /v1/matching/proposals/{id}/accept`, `POST /v1/matching/group-drafts`, `POST /v1/matching/group-drafts/confirm` |
| Reason codes | — | `capacity.exhausted` (409), `capacity.invalid` (422), `matching.group_not_allowed` (409), `matching.group_size` (422), `matching.not_a_candidate` (409), `matching.request_invalid` (422), `matching.unknown_matcher` (404), `proposal.expired` (409), `record.module_only` (422) |

## Who must follow

- **Modules on kernel-api** that build a `ListQuery` with a struct literal add `filter: None` (or use
  `..Default::default()`). A module that needs records 1.1 (`ListQuery.filter`) declares `records: "^1.1"`.
- **Code that builds `CommandDecl` or `UpdateDecl` literally** adds `module_only: false`; YAML packs need nothing
  (the field defaults to `false`).
- **Code that builds `Manifest` literally** adds `matching: MatchingFile::default()`.
- **Clients of the HTTP edge**: the new routes and reason codes are additions; existing answers are unchanged.
