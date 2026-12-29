# Contract v1

- **Status:** frozen (27 Nov 2026, main at the series-calendars merge), before planning steps 11–15 go wide.
- **Frozen files:** `contracts/v1/surface.txt` (Rust shapes, wire names, manifest formats, routes, reason codes),
  `contracts/v1/http.json` (generic edge, views, export, command route, problem document) and
  `contracts/v1/http-modules.json` (the scheduling module's routes), with their digests in `contracts/frozen.yaml`.
- **Checks:** `crates/fitness/tests/contract.rs` (surface), `crates/server/tests/contract_http.rs` and
  `crates/server/tests/slice1.rs::contract_v1_module_route_envelopes_are_unchanged_or_bumped` (HTTP, need Postgres),
  `crates/manifest/tests/starter_templates.rs` (templates). All run in `cargo test --workspace --all-features`, as CI
  does. The HTTP tests are behind the server's `testkit` feature: without `--all-features` they compile to nothing
  and report 0 tests, and without `KERNEL_TEST_DB` they skip (CI sets `KERNEL_REQUIRE_DB`, so there they fail
  instead).

This is what modules, packs and clients build against. It freezes what main had on 27 Nov 2026: nothing was
redesigned. Shapes that look wrong are listed in §6 as open items, to be changed in a later version.

## 1. What is frozen

| Shape | Source | Frozen in |
|---|---|---|
| Ids, request context, causes, values, list query | `crates/kernel-api/src/lib.rs` | `surface.txt` |
| Reasons and refusals (`Reason`, `PortError`, reason constants) | `crates/kernel-api/src/lib.rs`, codes in `packs/core/reasons.yaml` | `surface.txt` |
| Record and command ports (`Records`, `Write`) | `crates/kernel-api/src/lib.rs` | `surface.txt` |
| Job and automation interface (`TimerJob`, `Timers`, the runner's `Automations`, `ClaimedJob`, `JobOutcome`, `RunReport`, `JobKind`; the `automations.yaml` model) | `crates/kernel-api/src/lib.rs`, `crates/kernel/src/automations/{mod,run}.rs`, `crates/manifest/src/model/automations.rs` | `surface.txt` |
| Module wiring (module manifest, capabilities and their versions, dependency resolution and its refusals, the per-tenant switch) | `crates/manifest/src/modules.rs`, `CAPABILITIES` in kernel-api, `crates/kernel/src/modules.rs` | `surface.txt` |
| Manifest format: blueprint model and the manifest modules read, the format strings the loader accepts | `crates/manifest/src/lib.rs`, `model/*.rs`, `read_model.rs` | `surface.txt` |
| Wire names of the contract's enums (causes, target dimensions, channel modes, environments, audiences, input formats) | their `as_str` | `surface.txt` |
| Routes: method, path, action or command, entity, kind, preview (not the test API, not probe bodies) | `crates/server/routes.yaml` | `surface.txt` |
| Reason codes: code, status, parameters, retryable | `packs/core/reasons.yaml` | `surface.txt` |
| HTTP envelopes: records (create, detail, list, count, update, command, dry run, meta, CSV export), saved views (list, create, update, delete), the command route, the problem document | `crates/server/src/records.rs`, `api.rs`, `lib.rs` | `http.json` |
| HTTP answers of the scheduling module: periods (list, create), series (list, create, detail, extend), occurrences (list, create, detail, edit, report), report sign | `crates/server/src/api.rs` | `http-modules.json` |

How the Rust surface is read: per file, every item that is `pub` (outside `#[cfg(test)]`) or derives serde
(a file format, whatever its visibility), with docs, comments, function bodies and the private fields of non-serde
structs left out. A field, a variant, a signature, a derive, a serde attribute or a constant's value is a change; a
doc or a function body is not (`contract_check_reports_a_change_of_shape` plants each). Enum mappings to text live
in bodies, so their output is frozen separately (`## wire names`).

How HTTP is read: each response reduced to its shape (JSON types and envelope keys). A record's own fields are the
pack's, so they fold into one `<field>` entry, and `_can` into `<action>`; `id`, `version` and `tenant_id` keep
their names (a record that starts carrying `tenant_id` is a change). The meta document is frozen as its key sets.

## 2. Exact types (Rust)

The full list is `contracts/v1/surface.txt`; these are the ones every module touches, as on main.

```rust
pub struct TenantId(pub Uuid);
pub struct ActorId(pub Uuid);
pub struct RecordId(pub Uuid);
pub const SYSTEM_ACTOR: ActorId = ActorId(Uuid::nil());

pub enum Cause { User, Timer, Webhook, Flow }            // "user" | "timer" | "webhook" | "flow"
pub struct RequestCtx { pub tenant: TenantId, pub actor: ActorId, pub subject: ActorId, pub cause: Cause }
// RequestCtx::user(tenant, actor), ::on_behalf(tenant, actor, subject), ::system(tenant, cause)

pub enum Value { Null, Uuid(Uuid), Text(String), Int(i64), Bool(bool), Time(DateTime<Utc>), Date(NaiveDate), Json(serde_json::Value) }
pub type Record = BTreeMap<String, Value>;

pub enum Op { Eq, Lt, Le, Gt, Ge }
pub struct FieldFilter { pub field: String, pub op: Op, pub value: Value }
pub enum Dir { Asc, Desc }
pub struct ListQuery {
    pub filters: Vec<FieldFilter>, pub order_by: Option<(String, Dir)>, pub limit: Option<u32>,
    pub offset: Option<u32>, pub search: Option<(Vec<String>, String)>,
}

// Refusals (ADR 024): a declared code with typed parameters.
pub struct Reason { pub code: String, pub params: BTreeMap<String, serde_json::Value> }
pub enum PortError { NotFound, Forbidden, Invalid(Reason), Refused(Reason), Unavailable(Reason), Internal(String) }
pub type PortResult<T> = Result<T, PortError>;
pub const NOT_FOUND: &str = "record.not_found";
pub const FORBIDDEN: &str = "access.forbidden";
pub const INTERNAL: &str = "internal.error";
pub const STALE: &str = "record.stale";
pub const CONTENDED: &str = "write.contended";
// PortError::reason() -> Reason; ::is_recomputable() (stale or contended)

// Record and command ports. `entity` is the blueprint's table name.
pub enum Write {
    Create { entity: String, fields: Record },
    Update { entity: String, id: RecordId, fields: Record },            // fields carry `version`
    Command { entity: String, id: RecordId, command: String, inputs: Record, fields: Record },
    Deliver(Box<messaging::DeliveryIntent>),                            // outbox, same transaction
}
pub trait Records: Send + Sync {
    fn list(&self, ctx: &RequestCtx, entity: &str, query: ListQuery) -> impl Future<Output = PortResult<Vec<Record>>> + Send;
    fn get(&self, ctx: &RequestCtx, entity: &str, id: RecordId) -> impl Future<Output = PortResult<Record>> + Send;
    fn create(&self, ctx: &RequestCtx, entity: &str, fields: Record) -> impl Future<Output = PortResult<Record>> + Send;
    fn update(&self, ctx: &RequestCtx, entity: &str, id: RecordId, fields: Record) -> impl Future<Output = PortResult<Record>> + Send;
    fn command(&self, ctx: &RequestCtx, entity: &str, id: RecordId, command: &str, inputs: Record, fields: Record) -> impl Future<Output = PortResult<Record>> + Send;
    fn batch(&self, ctx: &RequestCtx, writes: Vec<Write>) -> impl Future<Output = PortResult<Vec<Record>>> + Send;
    fn dry_run(&self, ctx: &RequestCtx, writes: Vec<Write>) -> impl Future<Output = PortResult<Vec<Record>>> + Send;
}

// Jobs a module schedules (ADR 008); the same key scheduled twice is one job.
pub struct TimerJob { pub tenant: TenantId, pub at: DateTime<Utc>, pub kind: String, pub record: RecordId }
pub trait Timers: Send + Sync { fn schedule(&self, job: TimerJob) -> impl Future<Output = PortResult<()>> + Send; }
// Declared automations run by the kernel's runner (docs/automations.md):
pub enum JobOutcome { Done, Skipped(String), Retry, Dead(String), LostLease }

// Module wiring (gap 4): capabilities with their contract version (semver).
pub const CAPABILITIES: [(&str, &str); 6] = [("records", "1.0.0"), ("settings", "1.0.0"), ("clock", "1.0.0"),
    ("timers", "1.0.0"), ("video_rooms", "1.0.0"), ("channels", "1.0.0")];
```

Also frozen, read them in `surface.txt`: `Clock`, `ConfigKey`, `Settings` (`setting_for`, `setting`, `setting_at` for org-unit scope) and the `settings::*` typed reads,
`targets::{Dimension, Targets}`, `messaging::*` (`DeliveryIntent`, `Message`, `Receipt`, `Channels`,
`TextFormat`, `render`, `route`), `VideoRooms`, `RoomRequest`, `Room`, the `read::*` helpers, and the manifest
model (`Blueprint` and every type under it, `Module`, `Provides`, `Needs`, `Binding`, `ModuleRefusal`,
`AutomationsFile` and below, `Manifest` and its accessors).

**Module manifest** (`packs/<pack>/modules/<id>.yaml`, `format: module/1`):

```yaml
format: module/1
id: <module id>
version: <semver>
label: <label key>
provides: { entities: [], commands: ["<entity>.<command>"], routes: [{ method, path }], config_keys: [],
            reasons: [], blocks: [], jobs: ["<kind>" or "<kind prefix>."] }
needs: { modules: { <id>: "<semver range>" }, capabilities: { <capability>: "<semver range>" } }
bindings: { <slot>: { entity: <entity>, command: <command> } }   # the blueprint commands the module's code runs
```

## 3. HTTP envelopes

Exact shapes in `contracts/v1/http.json`; in short (`R` is a record: its fields, `id`, `version`, never
`tenant_id`):

| Route | Answer |
|---|---|
| `POST /v1/records/{entity}` | 201 `R` |
| `GET /v1/records/{entity}/{id}` | 200 `R` + `_can: { edit, <command>: bool }` |
| `GET /v1/records/{entity}` (`q`, `f.<field>`, `filter`, `sort`, `offset`, `limit`) | 200 `{ items: [R + _can], total, can: { create } }` |
| `GET /v1/records/{entity}/count` (`by=a,b`) | 200 `{ total, by }` |
| `PATCH /v1/records/{entity}/{id}` (body carries `version`) | 200 `R` |
| `POST /v1/records/{entity}/{id}/{command}` (body: fields, plus `inputs: {}`) | 200 `R` |
| any write above with `?dry_run=true` | 200 `{ dry_run: true, record: R }` |
| `POST /v1/commands/{table}/{id}/{command}` (body `{ inputs }`, `?dry_run=`) | 200 `{ dry_run, record }` (see §6, O1) |
| `GET /v1/meta/{entity}` | 200 `{ entity, label, fields[], states, status_field, list, commands, update_fields, create_fields, display, read_model, messages }` |
| `GET /v1/records/{entity}/export.csv` | 200 CSV, CRLF lines, first line the quoted field labels |
| `GET /v1/views/{entity}` | 200 `{ items: [V] }`, where `V` is `{ id, name, role, mine, definition: { filter, columns, sort }, degraded }` |
| `POST /v1/views/{entity}`, `PATCH /v1/views/{entity}/{id}` | 201 / 200 `V` |
| `DELETE /v1/views/{entity}/{id}` | 204, no body |
| `/v1/periods`, `/v1/series...`, `/v1/occurrences...`, `/v1/reports/{id}/sign` | the module's own documents, every key and type frozen in `http-modules.json` (lists are `{ items }`, series create is `{ series, occurrences }`) |
| any refusal | the declared status, `{ code, params, status, retryable? }`; an undeclared code is `internal.error` |

The routes themselves (method, path, the action or command each needs) are frozen from `routes.yaml` in
`surface.txt`; the codes a client can receive, with their status and parameters, from `packs/core/reasons.yaml`.

## 4. Record kinds and starter templates

Every blueprint on main is one of these kinds. `contracts/starter/` is a pack with one template per kind; it
loads next to the built-in packs through the external-pack validation (`starter_templates.rs`). Copy a template,
rename entity, table, labels and access type, then add fields.

| Kind | On main | Template | What it shows |
|---|---|---|---|
| `reference` | `service_type`, `classroom` | `catalogue_item` | generic edge, archive and reactivate, read-only state, behaviour flags |
| `person` | `learner` | `contact` | value rules, email format, kernel-owned `created_at`, computed read-model column |
| `link` | `engagement`, `membership`, `delegation` | `assignment` | `ref` fields with labels, an end command with inputs, `required_when` and `set`, a record rule |
| `scheduled` | `occurrence` (and the other dated records: `series`, `period`, `availability`) | `appointment` | timer transitions, derived status over the clock, a window rule |
| `child` | `participation` | `attendee` | a relation to its parent, a rule over the related parent, one row per parent and person |
| `document` | `report` | `visit_note` | subject-only sign with `set`, a lock once signed, a `json` field with a declared schema |

Org units (`org_unit`), memberships and delegations are platform contracts a pack declares once; the templates do
not repeat them, so they have no site scope. Add `site_id` with `ref: org_unit` and a `closure` access attribute
as `packs/tutoring` does.

## 5. Versioning

- The contract version is the last row of `contracts/frozen.yaml`. A change of any frozen shape fails CI until the
  branch has its next version, `contracts/vnext/` with `docs/contract-vnext.md` (what changed and who must follow; the
  check refuses a version without its document): `tools/contract/bump.py` reruns the failing tests with
  `CONTRACT_BLESS=1`, which writes `contracts/vnext/<file>`, copies the files that did not change and starts the
  document. vnext is not frozen and has no row: bump again after a further change. Review the change in the
  document's generated section "Contract diff": per file, `unchanged` or the diff from the frozen version it names.
  Every bump rewrites that section and keeps your notes. GitHub collapses `contracts/vnext/` (`.gitattributes`),
  because its three whole files show as new whatever changed; they still open with a click. The merge queue numbers
  it when the branch lands (main's newest + 1), adds its row, renames the document and writes its diff section again
  from the version it lands on (lane P1, `tools/merge-queue/renumber.py`); main never has a vnext.
- Never edit a frozen file or row: its digest is checked, so an edit in place fails as well.
- File format strings (`blueprint/1`, `module/1`...) change only when old files stop loading (a key removed,
  renamed or made required). A new optional key is a new contract version with the same file format.
- `CAPABILITIES` versions follow their own rule (minor when a port gains a method, major when one changes or
  goes); a capability change is also a contract version.
- Two branches that change the contract each have a vnext and never conflict on a number: the second to land gets
  the next one. When main froze a version after the branch's base, the queue merges each file three ways (the
  branch's base version, main's newest, vnext); a file both changed in the same lines is refused (`unnumbered`):
  rebase and bump again. Nobody picks a number by hand.

## 6. Open items (shapes kept as they are, thought wrong)

| # | Shape | Why it looks wrong | When |
|---|---|---|---|
| O1 | `POST /v1/commands/{table}/{id}/{command}` | Names the entity by its table, answers `{ dry_run, record }` where the records edge answers `R`, and its record carries `tenant_id`, which the records edge strips | Fold into the records edge in v2 |
| O2 | Timer jobs | No handler port: the server hands every due `TimerJob` to the scheduling module's derivation directly; `provides.jobs` matches kinds by prefix. A second module with jobs needs a `JobHandler` port (kind to handler) | When a second module schedules jobs |
| O3 | `entity` in `Records` and `Write` | It is the table name (`service_types`), while HTTP and manifests use the blueprint entity (`service_type`); modules keep table constants (debt H4) | v2 |
| O4 | `format:` of `pack.yaml`, `reasons.yaml`, `config-registry.yaml`, `config.yaml` | Not checked by the loader: any value loads | Small fix, next version |
| O5 | `ListQuery` | Equality and comparisons only; the rich typed filter (`kernel::filter`) is HTTP-only, so modules cannot use it | When a module needs it |
| O6 | `Value` | No decimal or money variant; charges and invoices (ADR 018) will need one | Money work; `Value::Decimal` (exact canonical text) from x-decimal-field, contract v61 |
| O7 | Meta `type` | Written as the Rust variant name lower-cased (`format!("{:?}")`): renaming a variant renames the wire value (now caught by the snapshot) | v2 |
| O8 | Problem status | Mapped through the built-in pack's reasons (`manifest::tutoring()`), not the tenant's pack | External packs serving tenants |
| O9 | Module slots | `Slot` and `bound` (resolving a binding) live in `mod-occurrences`; each new module would copy them | Move to `manifest` in v2 |
| O10 | The check itself | It cannot tell an additive change from a breaking one, so every change is a version | Revisit if bumps queue |
| O11 | Templates | Checked by the loader only, never run by the kernel (one pack per process, `packs/README.md` "Not yet") | With tenants on external packs |
