# Contract v7

- **Status:** frozen by `tools/contract/bump.py` from [contract v6](contract-v6.md) with branch
  `feat/record-trail-read` (planning step 14, backend part).
- **Frozen files:** `contracts/v7/surface.txt` changed; `http.json` and `http-modules.json` are v6's, unchanged.
- **Checks:** as v1 (`crates/fitness/tests/contract.rs`, `crates/server/tests/contract_http.rs`,
  `crates/server/tests/slice1.rs`).

## What changed

Additive, apart from one manifest field that became optional.

### New route: the history of a record

`GET /v1/history/{entity}/{id}` (action `view` on the entity; only blueprints the generic records edge serves).
The record is read first under the caller's view: a hidden record answers 404 like a missing one.

```json
{ "items": [ { "id": "…", "at": "…", "action": "move", "by_me": true, "cause": "user",
               "from_state": "planned", "to_state": "planned",
               "inputs": { "starts_at": "…", "ends_at": "…", "reason": "other", "detail": "…" } } ],
  "truncated": false }
```

Newest first, at most the caller's page size (the tenant's `api.page_size_max`, as lists, never above the kernel's
list maximum); `truncated` says more exist. Rows are served as the reader may see them: no actor id (`by_me` says
whether the reader acted), and an input holding a record id only when it names a reference field whose target the
reader can view (other id inputs are left out). `inputs` is null for plain writes; its values are text (a timestamp
in RFC 3339, a number in decimal); a nested value (an object or a list, such as an automation's shadow log) is left
out.
Kernel: `Kernel::history(ctx, entity, id, limit)` returning `History { entries: Vec<HistoryEntry>, truncated }`.

### Manifest: `create` / `update` may leave `fields` open

`UpdateDecl.fields` is now `Option<Vec<String>>`. A declaration gives `fields` (closes the list, as before) or
`module_only: true` with the list open (the generic edge refuses the write; module writes are not restricted). A
declaration with neither is refused at load. Existing packs are unchanged: every one gives `fields`.

### Occurrences on the generic records edge

The tutoring pack's `occurrence` now has `generic_api: true`, a `list` contract (search title; filter status,
starts_at, site, provider, beneficiary, mode, kind, series; sort starts_at, title, status) and module-only creates
and updates. `/v1/records/occurrence…`, `/v1/meta/occurrence` and the record commands serve it; a create or plain
update there answers `record.module_only`.

## Who must follow

- Code reading `UpdateDecl.fields` handles `None` (open list). In this repository: manifest, kernel catalog and the
  records edge, all updated here.
- Clients may read a record's history from the new route; nothing existing changed shape.
